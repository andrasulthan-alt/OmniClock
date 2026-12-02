//! The native methods of `app.omniclock.Native` (Java). Everything crosses as
//! plain strings or int arrays, so the JNI surface stays tiny.

use std::sync::atomic::Ordering;

use jni_sys::{jclass, jint, jintArray, jsize, jstring, JNIEnv};
use omniclock_core::{api, dots};
use serde::Deserialize;

use crate::{
    RingRequest, ENV_CHANGED, INSET_BOTTOM, INSET_TOP, IS24, NIGHT, RING_CLOSE, RING_REQUEST,
    SOUND_PICKED, TEXT_IN,
};

/// Commands the Java layer sends. Unknown ones go to the core.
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

/// Read a Java string (UTF-16, so emoji in labels survive).
///
/// # Safety
/// `env` must be a valid JNI environment for this thread and `s` a valid string or null.
pub unsafe fn read_string(env: *mut JNIEnv, s: jstring) -> String {
    if s.is_null() {
        return String::new();
    }
    let len = ((**env).v1_1.GetStringLength)(env, s).clamp(0, 1 << 20);
    let mut buf = vec![0u16; len as usize];
    ((**env).v1_2.GetStringRegion)(env, s, 0, len, buf.as_mut_ptr());
    String::from_utf16_lossy(&buf)
}

/// Make a Java string.
///
/// # Safety
/// `env` must be a valid JNI environment for this thread.
pub unsafe fn new_string(env: *mut JNIEnv, s: &str) -> jstring {
    let u: Vec<u16> = s.encode_utf16().collect();
    ((**env).v1_1.NewString)(env, u.as_ptr(), u.len() as jsize)
}

unsafe fn image_array(env: *mut JNIEnv, img: dots::Image) -> jintArray {
    let mut data: Vec<jint> = Vec::with_capacity(img.argb.len() + 2);
    data.push(img.width as jint);
    data.push(img.height as jint);
    data.extend(img.argb.iter().map(|&p| p as jint));
    let arr = ((**env).v1_1.NewIntArray)(env, data.len() as jsize);
    if !arr.is_null() {
        ((**env).v1_1.SetIntArrayRegion)(env, arr, 0, data.len() as jsize, data.as_ptr());
    }
    arr
}

/// `static native String call(String method, String json)`
///
/// # Safety
/// Called by the Java VM with valid arguments.
#[no_mangle]
pub unsafe extern "system" fn Java_app_omniclock_Native_call(
    env: *mut JNIEnv,
    _class: jclass,
    method: jstring,
    args: jstring,
) -> jstring {
    let m = read_string(env, method);
    let a = read_string(env, args);
    new_string(env, &handle(&m, &a))
}

/// `static native int[] renderText(String text, int heightPx, int color, int accentFrom, int accent)`
/// Returns `[width, height, pixels…]`.
///
/// # Safety
/// Called by the Java VM with valid arguments.
#[no_mangle]
pub unsafe extern "system" fn Java_app_omniclock_Native_renderText(
    env: *mut JNIEnv,
    _class: jclass,
    text: jstring,
    height_px: jint,
    color: jint,
    accent_from: jint,
    accent: jint,
) -> jintArray {
    let t: String = read_string(env, text).chars().take(16).collect();
    let img = dots::render_text(
        &t,
        height_px as f32,
        color as u32,
        accent_from.max(0) as usize,
        accent as u32,
    );
    image_array(env, img)
}

/// `static native int[] renderAnalog(int sizePx, int hour, int minute, int dots, int hand)`
/// Returns `[width, height, pixels…]`.
///
/// # Safety
/// Called by the Java VM with valid arguments.
#[no_mangle]
pub unsafe extern "system" fn Java_app_omniclock_Native_renderAnalog(
    env: *mut JNIEnv,
    _class: jclass,
    size_px: jint,
    hour: jint,
    minute: jint,
    dot_color: jint,
    hand: jint,
) -> jintArray {
    let img = dots::render_analog(
        size_px.max(0) as u32,
        hour.max(0) as u32,
        minute.max(0) as u32,
        dot_color as u32,
        hand as u32,
    );
    image_array(env, img)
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
