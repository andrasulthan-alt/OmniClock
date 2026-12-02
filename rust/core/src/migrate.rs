//! Copy alarms over from OmniClock 1.x.
//!
//! The Java side reads the old `alarms.db` (rows of the `alarm_templates` table) and
//! passes them here as JSON. Everything is validated again before it is kept.

use serde::Deserialize;

use crate::alarm::Alarm;
use crate::store::State;

#[derive(Debug, Deserialize)]
pub struct V1Alarm {
    pub hour: i64,
    pub minutes: i64,
    #[serde(default)]
    pub days_of_week: i64,
    #[serde(default)]
    pub enabled: i64,
    #[serde(default = "one")]
    pub vibrate: i64,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub ringtone: Option<String>,
}

fn one() -> i64 {
    1
}

/// Merge 1.x alarms into `state` once. Returns how many were added.
pub fn import_v1(state: &mut State, rows: Vec<V1Alarm>) -> usize {
    if state.imported_v1 {
        return 0;
    }
    state.imported_v1 = true;
    let mut added = 0;
    for r in rows {
        if !(0..24).contains(&r.hour) || !(0..60).contains(&r.minutes) {
            continue;
        }
        let ringtone = r.ringtone.filter(|s| !s.is_empty() && s != "silent");
        let a = Alarm {
            id: u32::MAX, // not an existing id → added as new
            hour: r.hour as u8,
            minute: r.minutes as u8,
            days: (r.days_of_week & 0x7f) as u8,
            enabled: r.enabled != 0,
            label: r.label,
            vibrate: r.vibrate != 0,
            ringtone,
            ..Default::default()
        };
        if state.save_alarm(a) != 0 {
            added += 1;
        }
    }
    added
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_once_and_validates() {
        let rows: Vec<V1Alarm> = serde_json::from_str(
            r#"[{"hour":6,"minutes":30,"days_of_week":31,"enabled":1,"vibrate":0,"label":"Work","ringtone":"content://media/internal/audio/media/12"},
                {"hour":25,"minutes":0},
                {"hour":8,"minutes":0,"ringtone":"silent"}]"#,
        )
        .unwrap();
        let mut st = State::default();
        assert_eq!(import_v1(&mut st, rows), 2);
        let a = &st.alarms[0];
        assert_eq!(
            (a.hour, a.minute, a.days, a.enabled, a.vibrate),
            (6, 30, 31, true, false)
        );
        assert_eq!(a.label, "Work");
        assert!(a.ringtone.is_some());
        assert_eq!(st.alarms[1].ringtone, None);
        assert!(!st.alarms[1].enabled);
        assert_eq!(
            import_v1(
                &mut st,
                vec![V1Alarm {
                    hour: 1,
                    minutes: 1,
                    days_of_week: 0,
                    enabled: 1,
                    vibrate: 1,
                    label: String::new(),
                    ringtone: None
                }]
            ),
            0
        );
    }
}
