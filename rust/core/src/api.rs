//! The one shared copy of the saved state, plus the small JSON command set the
//! Java layer uses (scheduling, ringing, notification buttons, importing 1.x).
//!
//! Java and the Rust UI run on different threads; both go through [`with`].

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use chrono::{Local, TimeZone};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::store::{Event, State, Store};

static STORE: Mutex<Option<Store>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// How late an alarm may still ring.
pub const RING_WINDOW_MS: i64 = 30 * 60_000;

/// Open the saved state in `dir` (only the first call counts).
pub fn init(dir: impl Into<PathBuf>) {
    let mut g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        let dir = dir.into();
        let _ = std::fs::create_dir_all(&dir);
        *g = Some(Store::open(&dir));
    }
}

/// For tests and the desktop preview.
pub fn init_memory(state: State) {
    *STORE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Store::memory(state));
}

/// Read the state.
pub fn read<R>(f: impl FnOnce(&State) -> R) -> R {
    let g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    match g.as_ref() {
        Some(s) => f(&s.state),
        None => f(&State::default()),
    }
}

/// Change the state; it is saved right away and the UI is told to refresh.
pub fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let store = g.get_or_insert_with(|| Store::memory(State::default()));
    let r = f(&mut store.state);
    store.state.sanitize();
    let _ = store.save();
    GENERATION.fetch_add(1, Ordering::SeqCst);
    r
}

/// Bumped on every change, so the UI can tell when Java changed something.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::SeqCst)
}

fn local(ms: i64) -> chrono::DateTime<Local> {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .unwrap_or_else(Local::now)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Args {
    now: i64,
    id: u32,
    kind: String,
    alarms: Vec<crate::migrate::V1Alarm>,
}

/// What to schedule with Android's AlarmManager.
pub fn schedule_info(now_ms: i64) -> Value {
    let now = local(now_ms);
    read(|st| {
        let next = st.next_event(&now);
        let alarm = st
            .next_alarm(&now)
            .map(|(id, at)| json!({ "id": id, "at": at }));
        json!({ "event": next, "alarm": alarm, "timer_at": st.timer.ends_at })
    })
}

/// Handle one command from Java. Unknown commands and bad input return an error
/// object instead of failing.
pub fn call(method: &str, args: &str) -> String {
    let a: Args = serde_json::from_str(args).unwrap_or_default();
    let now = if a.now > 0 {
        a.now
    } else {
        Local::now().timestamp_millis()
    };
    let out = match method {
        "schedule" => schedule_info(now),
        "fired" => fired(&a.kind, a.id, now),
        "dismiss" => {
            with(|st| match a.kind.as_str() {
                "timer" => stop_timer(st),
                _ => {
                    if let Some(al) = st.alarm_mut(a.id) {
                        al.finish();
                    }
                }
            });
            json!({ "ok": true })
        }
        "snooze" => {
            with(|st| match a.kind.as_str() {
                "timer" => st.timer.add_minute(now),
                _ => {
                    let m = st.settings.snooze_minutes;
                    if let Some(al) = st.alarm_mut(a.id) {
                        al.snooze(now, m);
                    }
                }
            });
            json!({ "ok": true })
        }
        "import_v1" => {
            let n = with(|st| crate::migrate::import_v1(st, a.alarms));
            json!({ "added": n })
        }
        "needs_import" => json!({ "needed": read(|st| !st.imported_v1) }),
        "mark_imported" => {
            with(|st| st.imported_v1 = true);
            json!({ "ok": true })
        }
        "theme" => json!({ "theme": read(|st| st.settings.theme) }),
        _ => json!({ "error": "unknown command" }),
    };
    out.to_string()
}

fn stop_timer(st: &mut State) {
    let d = st.timer.duration_ms;
    st.timer.reset();
    st.timer.duration_ms = d;
    st.timer.remaining_ms = d;
}

/// Something rang. Returns what the ringing screen and sound need.
fn fired(kind: &str, id: u32, now: i64) -> Value {
    if kind == "timer" {
        let was = with(|st| {
            // Only ring if it is really due (a late or doubled broadcast is ignored).
            match st.timer.ends_at {
                Some(end) if end <= now + 2_000 => st.timer.fire(),
                _ => false,
            }
        });
        let s = read(|st| st.settings.clone());
        return json!({
            "ring": was, "kind": "timer", "title": "Time's up", "label": "Timer",
            "vibrate": true, "ringtone": null,
            "silence_minutes": s.silence_minutes, "crescendo_seconds": 0,
        });
    }
    with(|st| {
        let s = st.settings.clone();
        let Some(a) = st.alarm_mut(id) else {
            return json!({ "ring": false });
        };
        // Ring if the alarm was due in the last 30 minutes (some phones deliver alarms
        // late) or within the next 2 minutes. Anything else is a stale or doubled wake-up.
        let (from, to) = (now - RING_WINDOW_MS, now + 120_000);
        let snoozed = a.snoozed_until.is_some_and(|t| (from..=to).contains(&t));
        let due = a.enabled
            && (snoozed || {
                match a
                    .next_occurrence(&local(from))
                    .map(|o| o.timestamp_millis())
                {
                    Some(o) if (from..=to).contains(&o) => {
                        a.rang_at = Some(o);
                        true
                    }
                    _ => false,
                }
            });
        json!({
            "ring": due, "kind": "alarm", "id": a.id,
            "title": crate::format_hm(a.hour as u32, a.minute as u32, true),
            "label": if a.label.is_empty() { "Alarm".to_string() } else { a.label.clone() },
            "vibrate": a.vibrate, "ringtone": a.ringtone,
            "silence_minutes": s.silence_minutes, "crescendo_seconds": s.crescendo_seconds,
        })
    })
}

/// The next thing that rings, for the UI ("Rings in …").
pub fn next_event_now() -> Option<Event> {
    let now = Local::now();
    read(|st| st.next_event(&now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alarm::{Alarm, ALL_DAYS};

    // One test, because the store is global.
    #[test]
    fn commands() {
        init_memory(State::default());
        let now = Local::now();
        let soon = now + chrono::Duration::minutes(5);
        let id = with(|st| {
            st.save_alarm(Alarm {
                hour: chrono::Timelike::hour(&soon) as u8,
                minute: chrono::Timelike::minute(&soon) as u8,
                days: ALL_DAYS,
                label: "Gym".into(),
                ..Default::default()
            })
        });
        let s: Value = serde_json::from_str(&call("schedule", "{}")).unwrap();
        assert_eq!(s["event"]["kind"], "alarm");
        assert_eq!(s["event"]["id"], id);
        assert_eq!(s["alarm"]["id"], id);
        assert!(s["timer_at"].is_null());
        let at = s["event"]["at"].as_i64().unwrap();

        let f: Value = serde_json::from_str(&call(
            "fired",
            &json!({"kind":"alarm","id":id,"now":at}).to_string(),
        ))
        .unwrap();
        assert_eq!(f["ring"], true);
        assert_eq!(f["label"], "Gym");
        // The same ring delivered twice: rung only once, and the next one is a day later.
        let f: Value = serde_json::from_str(&call(
            "fired",
            &json!({"kind":"alarm","id":id,"now":at}).to_string(),
        ))
        .unwrap();
        assert_eq!(f["ring"], false);
        let s: Value = serde_json::from_str(&call("schedule", "{}")).unwrap();
        assert!(s["event"]["at"].as_i64().unwrap() >= at + 23 * 3_600_000);
        // Delivered 10 minutes late (some phones do this): still rings.
        with(|st| st.alarm_mut(id).unwrap().rang_at = None);
        let late = json!({"kind":"alarm","id":id,"now":at + 600_000}).to_string();
        let f: Value = serde_json::from_str(&call("fired", &late)).unwrap();
        assert_eq!(f["ring"], true);
        // An hour off either way: a stale wake-up, not rung.
        for off in [3_600_000, -3_600_000] {
            let q = json!({"kind":"alarm","id":id,"now":at + off}).to_string();
            let f: Value = serde_json::from_str(&call("fired", &q)).unwrap();
            assert_eq!(f["ring"], false);
        }

        call(
            "snooze",
            &json!({"kind":"alarm","id":id,"now":at}).to_string(),
        );
        assert_eq!(
            read(|st| st.alarm(id).unwrap().snoozed_until),
            Some(at + 600_000)
        );
        call("dismiss", &json!({"kind":"alarm","id":id}).to_string());
        assert_eq!(read(|st| st.alarm(id).unwrap().snoozed_until), None);

        with(|st| st.timer.start(60_000, at));
        let f: Value = serde_json::from_str(&call(
            "fired",
            &json!({"kind":"timer","now":at + 60_000}).to_string(),
        ))
        .unwrap();
        assert_eq!(f["ring"], true);
        call("dismiss", &json!({"kind":"timer"}).to_string());
        assert_eq!(
            read(|st| (st.timer.remaining_ms, st.timer.is_running())),
            (60_000, false)
        );

        let r: Value =
            serde_json::from_str(&call("import_v1", r#"{"alarms":[{"hour":5,"minutes":0}]}"#))
                .unwrap();
        assert_eq!(r["added"], 1);
        assert_eq!(call("needs_import", "{}"), r#"{"needed":false}"#);
        assert!(call("nope", "garbage").contains("error"));
    }
}
