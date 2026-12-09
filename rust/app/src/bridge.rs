//! Commands from the Android side (`droid`) to the screens and the core. Everything
//! crosses as JSON text, the same commands the core understands.

use std::sync::atomic::Ordering;

use omniclock_core::api;
use serde::Deserialize;

use crate::{
    RingRequest, ENV_CHANGED, INSET_BOTTOM, INSET_TOP, IS24, NIGHT, RING_CLOSE, RING_REQUEST,
    SOUND_PICKED, TEXT_IN,
};

/// Commands from the Android side. Unknown ones go to the core.
pub fn handle(method: &str, args: &str) -> String {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct A {
        dir: String,
        is24: Option<bool>,
        night: Option<bool>,
        kind: String,
        id: u32,
        label: String,
        uri: String,
        name: String,
        top: u32,
        bottom: u32,
        key: String,
        text: String,
    }
    let a: A = serde_json::from_str(args).unwrap_or_default();
    match method {
        "init" => {
            if !a.dir.is_empty() {
                api::init(&a.dir);
            }
            r#"{"ok":true}"#.into()
        }
        "env" => {
            if let Some(v) = a.is24 {
                IS24.store(v, Ordering::Relaxed);
            }
            if let Some(v) = a.night {
                NIGHT.store(v, Ordering::Relaxed);
            }
            ENV_CHANGED.store(true, Ordering::Relaxed);
            r#"{"ok":true}"#.into()
        }
        "ring_ui" => {
            if let Ok(mut g) = RING_REQUEST.lock() {
                *g = Some(RingRequest {
                    kind: a.kind,
                    id: a.id,
                    label: a.label,
                });
            }
            r#"{"ok":true}"#.into()
        }
        "insets" => {
            // Screen pixels; anything above a quarter of a tall screen is not a bar.
            INSET_TOP.store(a.top.min(1000), Ordering::Relaxed);
            INSET_BOTTOM.store(a.bottom.min(1000), Ordering::Relaxed);
            ENV_CHANGED.store(true, Ordering::Relaxed);
            r#"{"ok":true}"#.into()
        }
        "text" => {
            if (a.key == "label" || a.key == "city") && a.text.len() <= 1000 {
                if let Ok(mut g) = TEXT_IN.lock() {
                    g.push((a.key, a.text));
                }
            }
            r#"{"ok":true}"#.into()
        }
        "back" => {
            crate::BACK.store(true, Ordering::Relaxed);
            r#"{"ok":true}"#.into()
        }
        "ring_close" => {
            RING_CLOSE.store(true, Ordering::Relaxed);
            r#"{"ok":true}"#.into()
        }
        "sound_picked" => {
            if let Ok(mut g) = SOUND_PICKED.lock() {
                let uri = if a.uri.starts_with("content://")
                    || a.uri.starts_with("android.resource://")
                {
                    a.uri
                } else {
                    String::new()
                };
                *g = Some((uri, a.name.chars().take(60).collect()));
            }
            r#"{"ok":true}"#.into()
        }
        _ => api::call(method, args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_commands() {
        api::init_memory(Default::default());
        assert_eq!(
            handle("env", r#"{"is24":false,"night":false}"#),
            r#"{"ok":true}"#
        );
        assert!(!IS24.load(Ordering::Relaxed));
        handle("sound_picked", r#"{"uri":"file:///x","name":"Bad"}"#);
        assert_eq!(
            SOUND_PICKED.lock().unwrap().take(),
            Some((String::new(), "Bad".into()))
        );
        handle("ring_ui", r#"{"kind":"alarm","id":3,"label":"Gym"}"#);
        assert_eq!(RING_REQUEST.lock().unwrap().take().unwrap().id, 3);
        assert!(handle("schedule", "{}").contains("event"));
    }
}
