//! OmniClock's Android side, written in Rust: the window and its bars, the text box,
//! alarms in Android's AlarmManager, the ringing sound, vibration and notifications,
//! and the home-screen widgets.
//!
//! Android only starts apps through Java classes (an Activity, a Service, broadcast
//! receivers, widget providers). Those classes in `rust/android` are a few lines each
//! and pass straight to the `Java_app_omniclock_Native_*` functions at the end of this
//! file. Everything else happens here, calling Android's API through JNI.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use jni::errors::{Error, LogErrorAndDefault, Result};
use jni::objects::{Global, JClass, JIntArray, JObject, JString};
use jni::sys::{jboolean, jint, jlong};
use jni::{Env, EnvUnowned, JavaVM};
use omniclock_core::dots;
use serde_json::{json, Value};

use crate::bridge;

// Ids and names shared with the Java classes and the manifest.
const PKG: &str = "app.omniclock";
const ACTION_FIRE: &str = "app.omniclock.FIRE";
const ACTION_DISMISS: &str = "app.omniclock.DISMISS";
const ACTION_SNOOZE: &str = "app.omniclock.SNOOZE";
const ACTION_RING: &str = "app.omniclock.RING";
/// Activity alias that opens the ringing screen. Not exported: only OmniClock can use it.
const RING_ALIAS: &str = "app.omniclock.Ring";
const CH_RING: &str = "ringing";
const CH_MISSED: &str = "missed";
const ID_RINGING: i32 = 1;
const ID_MISSED: i32 = 2;
const REQ_SOUND: i32 = 7;
const REQ_NOTIFY: i32 = 8;

// `Native.activity` events, `Native.receive` sources (see Native.java).
const CREATE: i32 = 0;
const CREATED: i32 = 1;
const NEW_INTENT: i32 = 2;
const RESUME: i32 = 3;
const CONFIG: i32 = 4;
const PERMISSIONS: i32 = 5;
const RESULT: i32 = 6;
const FROM_ALARM: i32 = 0;
const FROM_BOOT: i32 = 1;
const FROM_WIDGETS: i32 = 2;

// Android constants.
const PI_FLAGS: i32 = 0x0800_0000 | 0x0400_0000; // FLAG_UPDATE_CURRENT | FLAG_IMMUTABLE
const PI_IMMUTABLE: i32 = 0x0400_0000;
const NEW_TASK: i32 = 0x1000_0000;
const NO_USER_ACTION: i32 = 0x0004_0000;
const RTC_WAKEUP: i32 = 0;
const RTC: i32 = 1;
const RED_DARK: u32 = 0xffe8_302e;
const RED_LIGHT: u32 = 0xffd7_1921;

type Ref = Global<JObject<'static>>;

static STARTED: AtomicBool = AtomicBool::new(false);
static SDK: AtomicI32 = AtomicI32::new(0);
static ACTIVITY: Mutex<Option<Ref>> = Mutex::new(None);
static CALLBACK_CLASS: OnceLock<Global<JClass<'static>>> = OnceLock::new();
static BACK_CLASS: OnceLock<Global<JClass<'static>>> = OnceLock::new();

fn sdk() -> i32 {
    SDK.load(Ordering::Relaxed)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Ask the core (same commands as before, as JSON).
fn ask(method: &str, args: Value) -> Value {
    serde_json::from_str(&bridge::handle(method, &args.to_string())).unwrap_or(Value::Null)
}

fn tell(method: &str, args: Value) {
    let _ = bridge::handle(method, &args.to_string());
}

/// Print and clear a pending Java exception, so the next call can go ahead.
fn clear(env: &mut Env) {
    if env.exception_check() {
        env.exception_describe();
        env.exception_clear();
    }
}

/// Run `f`; if it fails (a Java exception included), clear the error and return None.
fn catch<'l, T>(env: &mut Env<'l>, f: impl FnOnce(&mut Env<'l>) -> Result<T>) -> Option<T> {
    match f(env) {
        Ok(v) => Some(v),
        Err(_) => {
            clear(env);
            None
        }
    }
}

fn global(env: &mut Env, obj: &JObject) -> Result<Ref> {
    env.new_global_ref(obj)
}

fn jtext(env: &mut Env, obj: JObject) -> Result<String> {
    if obj.is_null() {
        return Ok(String::new());
    }
    let s: JString = env.cast_local::<JString>(obj)?;
    s.try_to_string(env)
}

/// `obj.toString()`, or "" for null. Works for any CharSequence.
fn text_of(env: &mut Env, obj: &JObject) -> Result<String> {
    if obj.is_null() {
        return Ok(String::new());
    }
    let s = call!(
        env,
        obj,
        "java/lang/Object",
        "toString",
        "()Ljava/lang/String;"
    )?
    .l()?;
    jtext(env, s)
}

fn service<'l>(env: &mut Env<'l>, ctx: &JObject, name: &str) -> Result<JObject<'l>> {
    let n = env.new_string(name)?;
    call!(
        env,
        ctx,
        "android/content/Context",
        "getSystemService",
        "(Ljava/lang/String;)Ljava/lang/Object;",
        &n
    )?
    .l()
}

fn package_name(env: &mut Env, ctx: &JObject) -> Result<String> {
    let p = call!(
        env,
        ctx,
        "android/content/Context",
        "getPackageName",
        "()Ljava/lang/String;"
    )?
    .l()?;
    jtext(env, p)
}

fn uri<'l>(env: &mut Env<'l>, text: &str) -> Result<JObject<'l>> {
    let s = env.new_string(text)?;
    scall!(
        env,
        "android/net/Uri",
        "parse",
        "(Ljava/lang/String;)Landroid/net/Uri;",
        &s
    )?
    .l()
}

fn default_alarm_uri<'l>(env: &mut Env<'l>) -> Result<JObject<'l>> {
    sfield!(
        env,
        "android/provider/Settings$System",
        "DEFAULT_ALARM_ALERT_URI",
        "Landroid/net/Uri;"
    )?
    .l()
}

/// An Intent for one of OmniClock's own classes.
fn intent_for<'l>(env: &mut Env<'l>, ctx: &JObject, class: &str) -> Result<JObject<'l>> {
    let i = new!(env, "android/content/Intent", "()V")?;
    let name = env.new_string(format!("{PKG}.{class}"))?;
    call!(
        env,
        &i,
        "android/content/Intent",
        "setClassName",
        "(Landroid/content/Context;Ljava/lang/String;)Landroid/content/Intent;",
        ctx,
        &name
    )?;
    Ok(i)
}

fn put_str(env: &mut Env, i: &JObject, key: &str, value: &str) -> Result<()> {
    let k = env.new_string(key)?;
    let v = env.new_string(value)?;
    call!(
        env,
        i,
        "android/content/Intent",
        "putExtra",
        "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
        &k,
        &v
    )?;
    Ok(())
}

fn put_int(env: &mut Env, i: &JObject, key: &str, value: i32) -> Result<()> {
    let k = env.new_string(key)?;
    call!(
        env,
        i,
        "android/content/Intent",
        "putExtra",
        "(Ljava/lang/String;I)Landroid/content/Intent;",
        &k,
        value
    )?;
    Ok(())
}

fn put_bool(env: &mut Env, i: &JObject, key: &str, value: bool) -> Result<()> {
    let k = env.new_string(key)?;
    call!(
        env,
        i,
        "android/content/Intent",
        "putExtra",
        "(Ljava/lang/String;Z)Landroid/content/Intent;",
        &k,
        value
    )?;
    Ok(())
}

fn put_uri(env: &mut Env, i: &JObject, key: &str, value: &JObject) -> Result<()> {
    let k = env.new_string(key)?;
    call!(
        env,
        i,
        "android/content/Intent",
        "putExtra",
        "(Ljava/lang/String;Landroid/os/Parcelable;)Landroid/content/Intent;",
        &k,
        value
    )?;
    Ok(())
}

fn get_str(env: &mut Env, i: &JObject, key: &str) -> Result<String> {
    let k = env.new_string(key)?;
    let v = call!(
        env,
        i,
        "android/content/Intent",
        "getStringExtra",
        "(Ljava/lang/String;)Ljava/lang/String;",
        &k
    )?
    .l()?;
    jtext(env, v)
}

fn get_int(env: &mut Env, i: &JObject, key: &str) -> Result<i32> {
    let k = env.new_string(key)?;
    call!(
        env,
        i,
        "android/content/Intent",
        "getIntExtra",
        "(Ljava/lang/String;I)I",
        &k,
        0
    )?
    .i()
}

fn set_action(env: &mut Env, i: &JObject, action: &str) -> Result<()> {
    let a = env.new_string(action)?;
    call!(
        env,
        i,
        "android/content/Intent",
        "setAction",
        "(Ljava/lang/String;)Landroid/content/Intent;",
        &a
    )?;
    Ok(())
}

fn add_flags(env: &mut Env, i: &JObject, flags: i32) -> Result<()> {
    call!(
        env,
        i,
        "android/content/Intent",
        "addFlags",
        "(I)Landroid/content/Intent;",
        flags
    )?;
    Ok(())
}

fn broadcast<'l>(env: &mut Env<'l>, ctx: &JObject, req: i32, i: &JObject) -> Result<JObject<'l>> {
    scall!(
        env,
        "android/app/PendingIntent",
        "getBroadcast",
        "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;",
        ctx,
        req,
        i,
        PI_FLAGS
    )?
    .l()
}

fn open_activity<'l>(
    env: &mut Env<'l>,
    ctx: &JObject,
    req: i32,
    i: &JObject,
    flags: i32,
) -> Result<JObject<'l>> {
    scall!(
        env,
        "android/app/PendingIntent",
        "getActivity",
        "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;",
        ctx,
        req,
        i,
        flags
    )?
    .l()
}

fn start_activity(env: &mut Env, ctx: &JObject, i: &JObject) -> Result<()> {
    call!(
        env,
        ctx,
        "android/content/Context",
        "startActivity",
        "(Landroid/content/Intent;)V",
        i
    )?;
    Ok(())
}

/// A resource of the app by name (the Java side has no R class to hand over).
fn res_id(env: &mut Env, ctx: &JObject, name: &str, kind: &str) -> Result<i32> {
    let res = call!(
        env,
        ctx,
        "android/content/Context",
        "getResources",
        "()Landroid/content/res/Resources;"
    )?
    .l()?;
    let n = env.new_string(name)?;
    let k = env.new_string(kind)?;
    let p = env.new_string(PKG)?;
    call!(
        env,
        &res,
        "android/content/res/Resources",
        "getIdentifier",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
        &n,
        &k,
        &p
    )?
    .i()
}

fn density(env: &mut Env, ctx: &JObject) -> Result<f32> {
    let res = call!(
        env,
        ctx,
        "android/content/Context",
        "getResources",
        "()Landroid/content/res/Resources;"
    )?
    .l()?;
    let dm = call!(
        env,
        &res,
        "android/content/res/Resources",
        "getDisplayMetrics",
        "()Landroid/util/DisplayMetrics;"
    )?
    .l()?;
    field!(env, &dm, "android/util/DisplayMetrics", "density", "F")?.f()
}

fn system_night(env: &mut Env, ctx: &JObject) -> Result<bool> {
    let res = call!(
        env,
        ctx,
        "android/content/Context",
        "getResources",
        "()Landroid/content/res/Resources;"
    )?
    .l()?;
    let cfg = call!(
        env,
        &res,
        "android/content/res/Resources",
        "getConfiguration",
        "()Landroid/content/res/Configuration;"
    )?
    .l()?;
    let ui = field!(
        env,
        &cfg,
        "android/content/res/Configuration",
        "uiMode",
        "I"
    )?
    .i()?;
    Ok(ui & 0x30 == 0x20)
}

/// Dark screens: the app's own setting, or the phone's when it is "system".
fn is_dark(env: &mut Env, ctx: &JObject) -> bool {
    let night = catch(env, |env| system_night(env, ctx)).unwrap_or(true);
    match ask("theme", json!({}))["theme"]
        .as_str()
        .unwrap_or("system")
    {
        "dark" => true,
        "light" => false,
        _ => night,
    }
}

/// Java's `String.hashCode`, used as a request code so it matches the 1.x and 2.x ids.
fn java_hash(s: &str) -> i32 {
    s.encode_utf16()
        .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32))
}

// ---------------------------------------------------------------- callbacks

type Run = Box<dyn FnMut(&mut Env, &JObject) -> Result<()> + Send>;

struct Entry {
    run: Run,
    once: bool,
    group: i64,
}

static NEXT_ID: AtomicI64 = AtomicI64::new(1);
static CALLBACKS: Mutex<Option<HashMap<i64, Entry>>> = Mutex::new(None);
static DROPPED: Mutex<Option<HashSet<i64>>> = Mutex::new(None);

/// A `Callback` object (Runnable, listener, …) that runs `run` when Android calls it.
/// Callbacks in a group are forgotten together with `drop_group` (for one dialog).
fn callback<'l>(
    env: &mut Env<'l>,
    group: i64,
    once: bool,
    run: impl FnMut(&mut Env, &JObject) -> Result<()> + Send + 'static,
) -> Result<JObject<'l>> {
    callback_of(env, &CALLBACK_CLASS, group, once, Box::new(run))
}

fn callback_of<'l>(
    env: &mut Env<'l>,
    class: &OnceLock<Global<JClass<'static>>>,
    group: i64,
    once: bool,
    run: Run,
) -> Result<JObject<'l>> {
    let class = class.get().ok_or(Error::NullPtr("callback class"))?;
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut m) = CALLBACKS.lock() {
        m.get_or_insert_with(HashMap::new)
            .insert(id, Entry { run, once, group });
    }
    env.new_object(class, ::jni::jni_sig!("(J)V"), &[id.into()])
}

fn new_group() -> i64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

fn drop_group(group: i64) {
    if let Ok(mut m) = CALLBACKS.lock() {
        if let Some(m) = m.as_mut() {
            m.retain(|_, e| e.group != group);
        }
    }
    if let Ok(mut d) = DROPPED.lock() {
        d.get_or_insert_with(HashSet::new).insert(group);
    }
}

fn run_callback(env: &mut Env, id: i64, arg: &JObject) -> Result<()> {
    let taken = CALLBACKS
        .lock()
        .ok()
        .and_then(|mut m| m.as_mut().and_then(|m| m.remove(&id)));
    let Some(mut e) = taken else {
        return Ok(());
    };
    let result = (e.run)(env, arg);
    let dropped = e.group != 0
        && DROPPED
            .lock()
            .ok()
            .is_some_and(|d| d.as_ref().is_some_and(|d| d.contains(&e.group)));
    if !e.once && !dropped {
        if let Ok(mut m) = CALLBACKS.lock() {
            m.get_or_insert_with(HashMap::new).insert(id, e);
        }
    }
    result
}

/// Run `f` on Android's main thread with the activity. Used from the UI thread of the
/// Rust screens, which may not touch Android's views itself.
pub fn on_ui(f: impl FnOnce(&mut Env, &JObject) -> Result<()> + Send + 'static) {
    let Ok(vm) = JavaVM::singleton() else {
        return;
    };
    let _ = vm.attach_current_thread(|env| -> Result<()> {
        let act = match ACTIVITY.lock() {
            Ok(g) => match g.as_ref() {
                Some(a) => env.new_local_ref(a)?,
                None => return Ok(()),
            },
            Err(_) => return Ok(()),
        };
        let mut f = Some(f);
        let run = callback(env, 0, true, move |env, _| {
            let act = match ACTIVITY.lock() {
                Ok(g) => match g.as_ref() {
                    Some(a) => env.new_local_ref(a)?,
                    None => return Ok(()),
                },
                Err(_) => return Ok(()),
            };
            match f.take() {
                Some(f) => f(env, &act),
                None => Ok(()),
            }
        })?;
        call!(
            env,
            &act,
            "android/app/Activity",
            "runOnUiThread",
            "(Ljava/lang/Runnable;)V",
            &run
        )?;
        Ok(())
    });
}

// ---------------------------------------------------------------- start

/// Once per process: open the saved state (in device-protected storage, so alarms work
/// before the first unlock), create the notification channels, import 1.x alarms.
fn start(env: &mut Env, ctx: &JObject) -> Result<()> {
    if STARTED.load(Ordering::Relaxed) {
        return Ok(());
    }
    let level = sfield!(env, "android/os/Build$VERSION", "SDK_INT", "I")?.i()?;
    SDK.store(level, Ordering::Relaxed);
    if CALLBACK_CLASS.get().is_none() {
        let c = env.find_class(::jni::jni_str!("app/omniclock/Callback"))?;
        let _ = CALLBACK_CLASS.set(env.new_global_ref(&c)?);
    }
    if level >= 33 && BACK_CLASS.get().is_none() {
        let c = env.find_class(::jni::jni_str!("app/omniclock/BackCallback"))?;
        let _ = BACK_CLASS.set(env.new_global_ref(&c)?);
    }
    let app = call!(
        env,
        ctx,
        "android/content/Context",
        "getApplicationContext",
        "()Landroid/content/Context;"
    )?
    .l()?;
    let app = if app.is_null() {
        env.new_local_ref(ctx)?
    } else {
        app
    };
    let safe = call!(
        env,
        &app,
        "android/content/Context",
        "createDeviceProtectedStorageContext",
        "()Landroid/content/Context;"
    )?
    .l()?;
    let dir = call!(
        env,
        &safe,
        "android/content/Context",
        "getFilesDir",
        "()Ljava/io/File;"
    )?
    .l()?;
    let path = call!(
        env,
        &dir,
        "java/io/File",
        "getAbsolutePath",
        "()Ljava/lang/String;"
    )?
    .l()?;
    let path = jtext(env, path)?;
    tell("init", json!({ "dir": path }));
    STARTED.store(true, Ordering::Relaxed);
    catch(env, |env| create_channels(env, &app));
    catch(env, |env| import_v1(env, &app));
    Ok(())
}

fn create_channels(env: &mut Env, ctx: &JObject) -> Result<()> {
    let nm = service(env, ctx, "notification")?;
    if nm.is_null() {
        return Ok(());
    }
    let null = JObject::null();
    let id = env.new_string(CH_RING)?;
    let name = env.new_string("Ringing alarms and timers")?;
    let ring = new!(
        env,
        "android/app/NotificationChannel",
        "(Ljava/lang/String;Ljava/lang/CharSequence;I)V",
        &id,
        &name,
        4
    )?;
    // The alarm sound is played by OmniClock itself.
    call!(
        env,
        &ring,
        "android/app/NotificationChannel",
        "setSound",
        "(Landroid/net/Uri;Landroid/media/AudioAttributes;)V",
        &null,
        &null
    )?;
    call!(
        env,
        &ring,
        "android/app/NotificationChannel",
        "enableVibration",
        "(Z)V",
        false
    )?;
    call!(
        env,
        &ring,
        "android/app/NotificationChannel",
        "setLockscreenVisibility",
        "(I)V",
        1
    )?;
    call!(
        env,
        &nm,
        "android/app/NotificationManager",
        "createNotificationChannel",
        "(Landroid/app/NotificationChannel;)V",
        &ring
    )?;
    let id = env.new_string(CH_MISSED)?;
    let name = env.new_string("Missed alarms")?;
    let missed = new!(
        env,
        "android/app/NotificationChannel",
        "(Ljava/lang/String;Ljava/lang/CharSequence;I)V",
        &id,
        &name,
        3
    )?;
    call!(
        env,
        &nm,
        "android/app/NotificationManager",
        "createNotificationChannel",
        "(Landroid/app/NotificationChannel;)V",
        &missed
    )?;
    Ok(())
}

/// Copy the alarms of OmniClock 1.x once. The core checks every value again.
fn import_v1(env: &mut Env, ctx: &JObject) -> Result<()> {
    if !ask("needs_import", json!({}))["needed"]
        .as_bool()
        .unwrap_or(false)
    {
        return Ok(());
    }
    let name = env.new_string("alarms.db")?;
    let safe = call!(
        env,
        ctx,
        "android/content/Context",
        "createDeviceProtectedStorageContext",
        "()Landroid/content/Context;"
    )?
    .l()?;
    let mut db = call!(
        env,
        &safe,
        "android/content/Context",
        "getDatabasePath",
        "(Ljava/lang/String;)Ljava/io/File;",
        &name
    )?
    .l()?;
    if !call!(env, &db, "java/io/File", "exists", "()Z")?.z()? {
        db = call!(
            env,
            ctx,
            "android/content/Context",
            "getDatabasePath",
            "(Ljava/lang/String;)Ljava/io/File;",
            &name
        )?
        .l()?;
    }
    let mut rows = Vec::new();
    if call!(env, &db, "java/io/File", "exists", "()Z")?.z()? {
        let path = call!(env, &db, "java/io/File", "getPath", "()Ljava/lang/String;")?.l()?;
        // Not readable right now (for example before the first unlock): try next start.
        if catch(env, |env| read_v1(env, &path, &mut rows)).is_none() {
            return Ok(());
        }
    }
    tell("import_v1", json!({ "alarms": rows }));
    Ok(())
}

fn read_v1(env: &mut Env, path: &JObject, rows: &mut Vec<Value>) -> Result<()> {
    let null = JObject::null();
    let d = scall!(env, "android/database/sqlite/SQLiteDatabase", "openDatabase", "(Ljava/lang/String;Landroid/database/sqlite/SQLiteDatabase$CursorFactory;I)Landroid/database/sqlite/SQLiteDatabase;", path, &null, 1)?.l()?;
    let result = catch(env, |env| {
        let names = [
            "hour",
            "minutes",
            "daysofweek",
            "enabled",
            "vibrate",
            "label",
            "ringtone",
        ];
        let cols = env.new_object_array(
            names.len() as i32,
            ::jni::jni_str!("java/lang/String"),
            &null,
        )?;
        for (i, n) in names.iter().enumerate() {
            let s = env.new_string(n)?;
            cols.set_element(env, i, &s)?;
        }
        let table = env.new_string("alarm_templates")?;
        let order = env.new_string("hour, minutes")?;
        let c = call!(env, &d, "android/database/sqlite/SQLiteDatabase", "query", "(Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;", &table, &cols, &null, &null, &null, &null, &order)?.l()?;
        let read = catch(env, |env| {
            while rows.len() < 100
                && call!(env, &c, "android/database/Cursor", "moveToNext", "()Z")?.z()?
            {
                // One local frame per row: older Android allows only 512 local references.
                let row = env.with_local_frame(16, |env| -> Result<Value> {
                    let int = |env: &mut Env, i: i32| -> Result<i32> {
                        call!(env, &c, "android/database/Cursor", "getInt", "(I)I", i)?.i()
                    };
                    let text = |env: &mut Env, i: i32| -> Result<Option<String>> {
                        if call!(env, &c, "android/database/Cursor", "isNull", "(I)Z", i)?.z()? {
                            return Ok(None);
                        }
                        let s = call!(
                            env,
                            &c,
                            "android/database/Cursor",
                            "getString",
                            "(I)Ljava/lang/String;",
                            i
                        )?
                        .l()?;
                        Ok(Some(jtext(env, s)?))
                    };
                    Ok(json!({
                        "hour": int(env, 0)?,
                        "minutes": int(env, 1)?,
                        "days_of_week": int(env, 2)?,
                        "enabled": int(env, 3)?,
                        "vibrate": int(env, 4)?,
                        "label": text(env, 5)?.unwrap_or_default(),
                        "ringtone": text(env, 6)?,
                    }))
                })?;
                rows.push(row);
            }
            Ok(())
        });
        catch(env, |env| {
            call!(env, &c, "android/database/Cursor", "close", "()V").map(|_| ())
        });
        read.ok_or(Error::NullPtr("cursor"))
    });
    catch(env, |env| {
        call!(
            env,
            &d,
            "android/database/sqlite/SQLiteDatabase",
            "close",
            "()V"
        )
        .map(|_| ())
    });
    result.ok_or(Error::NullPtr("alarms.db"))
}

// ---------------------------------------------------------------- activity

fn activity(
    env: &mut Env,
    a: &JObject,
    event: i32,
    code: i32,
    result: i32,
    intent: &JObject,
) -> Result<()> {
    match event {
        CREATE => {
            start(env, a)?;
            let g = global(env, a)?;
            if let Ok(mut slot) = ACTIVITY.lock() {
                *slot = Some(g);
            }
            // Before the UI starts, so it opens straight on the ringing screen.
            catch(env, |env| handle_ring(env, a, intent));
            catch(env, |env| send_env(env, a));
        }
        CREATED => created(env, a)?,
        NEW_INTENT => {
            catch(env, |env| handle_ring(env, a, intent));
        }
        RESUME => {
            catch(env, |env| send_env(env, a));
            catch(env, |env| send_insets(env, a));
            let dark = is_dark(env, a);
            catch(env, |env| apply_bars(env, a, dark));
            catch(env, |env| reschedule(env, a));
        }
        CONFIG => {
            catch(env, |env| send_env(env, a));
            catch(env, |env| send_insets(env, a));
            let dark = is_dark(env, a);
            catch(env, |env| apply_bars(env, a, dark));
        }
        PERMISSIONS if code == REQ_NOTIFY => ask_full_screen_once(env, a)?,
        RESULT if code == REQ_SOUND && result == -1 => sound_picked(env, a, intent)?,
        _ => {}
    }
    Ok(())
}

fn window<'l>(env: &mut Env<'l>, a: &JObject) -> Result<JObject<'l>> {
    call!(
        env,
        a,
        "android/app/Activity",
        "getWindow",
        "()Landroid/view/Window;"
    )?
    .l()
}

fn decor<'l>(env: &mut Env<'l>, w: &JObject) -> Result<JObject<'l>> {
    call!(
        env,
        w,
        "android/view/Window",
        "getDecorView",
        "()Landroid/view/View;"
    )?
    .l()
}

/// After the activity's own onCreate: edge-to-edge window, bars, Back, permissions.
fn created(env: &mut Env, a: &JObject) -> Result<()> {
    let w = window(env, a)?;
    call!(
        env,
        &w,
        "android/view/Window",
        "setStatusBarColor",
        "(I)V",
        0
    )?;
    call!(
        env,
        &w,
        "android/view/Window",
        "setNavigationBarColor",
        "(I)V",
        0
    )?;
    if sdk() >= 30 {
        call!(
            env,
            &w,
            "android/view/Window",
            "setDecorFitsSystemWindows",
            "(Z)V",
            false
        )?;
    }
    let dark = is_dark(env, a);
    catch(env, |env| apply_bars(env, a, dark));
    // The screens are drawn edge to edge; tell them how much room the bars take.
    let d = decor(env, &w)?;
    let act = global(env, a)?;
    let listener = callback(env, 0, false, move |env, _| {
        catch(env, |env| send_insets(env, &act));
        Ok(())
    })?;
    call!(
        env,
        &d,
        "android/view/View",
        "setOnApplyWindowInsetsListener",
        "(Landroid/view/View$OnApplyWindowInsetsListener;)V",
        &listener
    )?;
    if sdk() >= 33 {
        // Android 13+ no longer sends Back as a key: the screens close their top layer,
        // or leave when there is nothing left to close.
        catch(env, |env| {
            let dispatcher = call!(
                env,
                a,
                "android/app/Activity",
                "getOnBackInvokedDispatcher",
                "()Landroid/window/OnBackInvokedDispatcher;"
            )?
            .l()?;
            let back = callback_of(
                env,
                &BACK_CLASS,
                0,
                false,
                Box::new(|_, _| {
                    tell("back", json!({}));
                    Ok(())
                }),
            )?;
            call!(
                env,
                &dispatcher,
                "android/window/OnBackInvokedDispatcher",
                "registerOnBackInvokedCallback",
                "(ILandroid/window/OnBackInvokedCallback;)V",
                0,
                &back
            )?;
            Ok(())
        });
    }
    catch(env, |env| ask_permissions(env, a));
    Ok(())
}

/// Only OmniClock's own ringing notification may open the ringing screen. It comes in
/// through the Ring alias, which other apps cannot start.
fn handle_ring(env: &mut Env, a: &JObject, intent: &JObject) -> Result<()> {
    if intent.is_null() {
        return Ok(());
    }
    let action = call!(
        env,
        intent,
        "android/content/Intent",
        "getAction",
        "()Ljava/lang/String;"
    )?
    .l()?;
    if jtext(env, action)? != ACTION_RING {
        return Ok(());
    }
    let comp = call!(
        env,
        intent,
        "android/content/Intent",
        "getComponent",
        "()Landroid/content/ComponentName;"
    )?
    .l()?;
    if comp.is_null() {
        return Ok(());
    }
    let class = call!(
        env,
        &comp,
        "android/content/ComponentName",
        "getClassName",
        "()Ljava/lang/String;"
    )?
    .l()?;
    if jtext(env, class)? != RING_ALIAS {
        return Ok(());
    }
    let kind = get_str(env, intent, "kind")?;
    let id = get_int(env, intent, "id")?;
    let label = get_str(env, intent, "label")?;
    tell("ring_ui", json!({ "kind": kind, "id": id, "label": label }));
    show_over_lock_screen(env, a, true)
}

fn show_over_lock_screen(env: &mut Env, a: &JObject, on: bool) -> Result<()> {
    if sdk() >= 27 {
        call!(
            env,
            a,
            "android/app/Activity",
            "setShowWhenLocked",
            "(Z)V",
            on
        )?;
        call!(
            env,
            a,
            "android/app/Activity",
            "setTurnScreenOn",
            "(Z)V",
            on
        )?;
    } else {
        let w = window(env, a)?;
        let flags = 0x0008_0000 | 0x0020_0000; // FLAG_SHOW_WHEN_LOCKED | FLAG_TURN_SCREEN_ON
        if on {
            call!(env, &w, "android/view/Window", "addFlags", "(I)V", flags)?;
        } else {
            call!(env, &w, "android/view/Window", "clearFlags", "(I)V", flags)?;
        }
    }
    Ok(())
}

/// Room taken by the status bar, the navigation bar and the camera cutout. The insets a
/// listener receives may already be used up by a parent view (they then read as zero
/// when drawing edge to edge), so the window manager is asked instead, as Slint does.
fn send_insets(env: &mut Env, a: &JObject) -> Result<()> {
    let (top, bottom) = if sdk() >= 30 {
        let wm = call!(
            env,
            a,
            "android/app/Activity",
            "getWindowManager",
            "()Landroid/view/WindowManager;"
        )?
        .l()?;
        let m = call!(
            env,
            &wm,
            "android/view/WindowManager",
            "getCurrentWindowMetrics",
            "()Landroid/view/WindowMetrics;"
        )?
        .l()?;
        let wi = call!(
            env,
            &m,
            "android/view/WindowMetrics",
            "getWindowInsets",
            "()Landroid/view/WindowInsets;"
        )?
        .l()?;
        let bars = scall!(env, "android/view/WindowInsets$Type", "systemBars", "()I")?.i()?;
        let cutout = scall!(
            env,
            "android/view/WindowInsets$Type",
            "displayCutout",
            "()I"
        )?
        .i()?;
        let i1 = call!(
            env,
            &wi,
            "android/view/WindowInsets",
            "getInsets",
            "(I)Landroid/graphics/Insets;",
            bars
        )?
        .l()?;
        let i2 = call!(
            env,
            &wi,
            "android/view/WindowInsets",
            "getInsets",
            "(I)Landroid/graphics/Insets;",
            cutout
        )?
        .l()?;
        let i = scall!(
            env,
            "android/graphics/Insets",
            "max",
            "(Landroid/graphics/Insets;Landroid/graphics/Insets;)Landroid/graphics/Insets;",
            &i1,
            &i2
        )?
        .l()?;
        (
            field!(env, &i, "android/graphics/Insets", "top", "I")?.i()?,
            field!(env, &i, "android/graphics/Insets", "bottom", "I")?.i()?,
        )
    } else {
        let w = window(env, a)?;
        let d = decor(env, &w)?;
        let wi = call!(
            env,
            &d,
            "android/view/View",
            "getRootWindowInsets",
            "()Landroid/view/WindowInsets;"
        )?
        .l()?;
        if wi.is_null() {
            return Ok(());
        }
        (
            call!(
                env,
                &wi,
                "android/view/WindowInsets",
                "getStableInsetTop",
                "()I"
            )?
            .i()?,
            call!(
                env,
                &wi,
                "android/view/WindowInsets",
                "getStableInsetBottom",
                "()I"
            )?
            .i()?,
        )
    };
    tell(
        "insets",
        json!({ "top": top.max(0), "bottom": bottom.max(0) }),
    );
    Ok(())
}

fn send_env(env: &mut Env, ctx: &JObject) -> Result<()> {
    let is24 = scall!(
        env,
        "android/text/format/DateFormat",
        "is24HourFormat",
        "(Landroid/content/Context;)Z",
        ctx
    )?
    .z()?;
    let night = system_night(env, ctx)?;
    tell("env", json!({ "is24": is24, "night": night }));
    Ok(())
}

/// Status and navigation bar colours and icons for a dark or light screen.
fn apply_bars(env: &mut Env, a: &JObject, dark: bool) -> Result<()> {
    let w = window(env, a)?;
    let d = decor(env, &w)?;
    let bg = if dark { 0xff00_0000u32 } else { 0xfff2_f2f2 } as i32;
    call!(
        env,
        &d,
        "android/view/View",
        "setBackgroundColor",
        "(I)V",
        bg
    )?;
    if sdk() >= 30 {
        let c = call!(
            env,
            &w,
            "android/view/Window",
            "getInsetsController",
            "()Landroid/view/WindowInsetsController;"
        )?
        .l()?;
        if !c.is_null() {
            let light = 8 | 16; // APPEARANCE_LIGHT_STATUS_BARS | APPEARANCE_LIGHT_NAVIGATION_BARS
            call!(
                env,
                &c,
                "android/view/WindowInsetsController",
                "setSystemBarsAppearance",
                "(II)V",
                if dark { 0 } else { light },
                light
            )?;
        }
    } else {
        let flags = if dark { 0 } else { 0x2000 | 0x10 }; // SYSTEM_UI_FLAG_LIGHT_STATUS/NAVIGATION_BAR
        call!(
            env,
            &d,
            "android/view/View",
            "setSystemUiVisibility",
            "(I)V",
            flags
        )?;
        call!(
            env,
            &w,
            "android/view/Window",
            "setStatusBarColor",
            "(I)V",
            bg
        )?;
        call!(
            env,
            &w,
            "android/view/Window",
            "setNavigationBarColor",
            "(I)V",
            bg
        )?;
    }
    Ok(())
}

fn ask_permissions(env: &mut Env, a: &JObject) -> Result<()> {
    if sdk() >= 33 {
        let perm = env.new_string("android.permission.POST_NOTIFICATIONS")?;
        let granted = call!(
            env,
            a,
            "android/content/Context",
            "checkSelfPermission",
            "(Ljava/lang/String;)I",
            &perm
        )?
        .i()?;
        if granted != 0 {
            let arr = env.new_object_array(1, ::jni::jni_str!("java/lang/String"), &perm)?;
            call!(
                env,
                a,
                "android/app/Activity",
                "requestPermissions",
                "([Ljava/lang/String;I)V",
                &arr,
                REQ_NOTIFY
            )?;
            return Ok(());
        }
    }
    ask_full_screen_once(env, a)
}

/// Android 14+: the ringing screen over the lock screen needs this switch on. Asked once.
fn ask_full_screen_once(env: &mut Env, a: &JObject) -> Result<()> {
    if sdk() < 34 {
        return Ok(());
    }
    let nm = service(env, a, "notification")?;
    if nm.is_null()
        || call!(
            env,
            &nm,
            "android/app/NotificationManager",
            "canUseFullScreenIntent",
            "()Z"
        )?
        .z()?
    {
        return Ok(());
    }
    let safe = call!(
        env,
        a,
        "android/content/Context",
        "createDeviceProtectedStorageContext",
        "()Landroid/content/Context;"
    )?
    .l()?;
    let name = env.new_string("shell")?;
    let prefs = call!(
        env,
        &safe,
        "android/content/Context",
        "getSharedPreferences",
        "(Ljava/lang/String;I)Landroid/content/SharedPreferences;",
        &name,
        0
    )?
    .l()?;
    let key = env.new_string("asked_fsi")?;
    if call!(
        env,
        &prefs,
        "android/content/SharedPreferences",
        "getBoolean",
        "(Ljava/lang/String;Z)Z",
        &key,
        false
    )?
    .z()?
    {
        return Ok(());
    }
    let ed = call!(
        env,
        &prefs,
        "android/content/SharedPreferences",
        "edit",
        "()Landroid/content/SharedPreferences$Editor;"
    )?
    .l()?;
    call!(
        env,
        &ed,
        "android/content/SharedPreferences$Editor",
        "putBoolean",
        "(Ljava/lang/String;Z)Landroid/content/SharedPreferences$Editor;",
        &key,
        true
    )?;
    call!(
        env,
        &ed,
        "android/content/SharedPreferences$Editor",
        "apply",
        "()V"
    )?;
    catch(env, |env| {
        let pkg = package_name(env, a)?;
        let u = uri(env, &format!("package:{pkg}"))?;
        let action = env.new_string("android.settings.MANAGE_APP_USE_FULL_SCREEN_INTENT")?;
        let i = new!(
            env,
            "android/content/Intent",
            "(Ljava/lang/String;Landroid/net/Uri;)V",
            &action,
            &u
        )?;
        start_activity(env, a, &i)
    });
    Ok(())
}

/// A line of text typed in Android's own text box; it goes back to the core as "text".
fn edit_text(
    env: &mut Env,
    a: &JObject,
    key: &str,
    title: &str,
    text: &str,
    max: usize,
    live: bool,
) -> Result<()> {
    if call!(env, a, "android/app/Activity", "isFinishing", "()Z")?.z()? {
        return Ok(());
    }
    let input = new!(
        env,
        "android/widget/EditText",
        "(Landroid/content/Context;)V",
        a
    )?;
    call!(
        env,
        &input,
        "android/widget/TextView",
        "setSingleLine",
        "(Z)V",
        true
    )?;
    let limit = new!(
        env,
        "android/text/InputFilter$LengthFilter",
        "(I)V",
        max.clamp(1, 100) as i32
    )?;
    let filters = env.new_object_array(1, ::jni::jni_str!("android/text/InputFilter"), &limit)?;
    call!(
        env,
        &input,
        "android/widget/TextView",
        "setFilters",
        "([Landroid/text/InputFilter;)V",
        &filters
    )?;
    let t = env.new_string(text)?;
    call!(
        env,
        &input,
        "android/widget/TextView",
        "setText",
        "(Ljava/lang/CharSequence;)V",
        &t
    )?;
    let typed = call!(
        env,
        &input,
        "android/widget/EditText",
        "getText",
        "()Landroid/text/Editable;"
    )?
    .l()?;
    let len = call!(env, &typed, "java/lang/CharSequence", "length", "()I")?.i()?;
    call!(
        env,
        &input,
        "android/widget/EditText",
        "setSelection",
        "(I)V",
        len
    )?;
    call!(
        env,
        &input,
        "android/widget/TextView",
        "setImeOptions",
        "(I)V",
        if live { 3 } else { 6 }
    )?; // SEARCH : DONE
    let pad = (20.0 * density(env, a)?).round() as i32;
    let frame = new!(
        env,
        "android/widget/FrameLayout",
        "(Landroid/content/Context;)V",
        a
    )?;
    call!(
        env,
        &frame,
        "android/view/View",
        "setPadding",
        "(IIII)V",
        pad,
        pad / 2,
        pad,
        0
    )?;
    call!(
        env,
        &frame,
        "android/view/ViewGroup",
        "addView",
        "(Landroid/view/View;)V",
        &input
    )?;

    // Theme_DeviceDefault_Dialog_Alert / Theme_DeviceDefault_Light_Dialog_Alert
    let theme = if is_dark(env, a) {
        16_974_545
    } else {
        16_974_546
    };
    let b = new!(
        env,
        "android/app/AlertDialog$Builder",
        "(Landroid/content/Context;I)V",
        a,
        theme
    )?;
    let title = env.new_string(title)?;
    call!(
        env,
        &b,
        "android/app/AlertDialog$Builder",
        "setTitle",
        "(Ljava/lang/CharSequence;)Landroid/app/AlertDialog$Builder;",
        &title
    )?;
    call!(
        env,
        &b,
        "android/app/AlertDialog$Builder",
        "setView",
        "(Landroid/view/View;)Landroid/app/AlertDialog$Builder;",
        &frame
    )?;
    let group = new_group();
    let (k, g) = (key.to_string(), global(env, &input)?);
    let done = callback(env, group, false, move |env, _| send_text(env, &k, &g))?;
    let done_text = env.new_string("Done")?;
    call!(env, &b, "android/app/AlertDialog$Builder", "setPositiveButton", "(Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;", &done_text, &done)?;
    let cancel_text = env.new_string("Cancel")?;
    let null = JObject::null();
    call!(env, &b, "android/app/AlertDialog$Builder", "setNegativeButton", "(Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;", &cancel_text, &null)?;
    let dialog = call!(
        env,
        &b,
        "android/app/AlertDialog$Builder",
        "create",
        "()Landroid/app/AlertDialog;"
    )?
    .l()?;
    if live {
        // Search as you type; the results show under the box.
        let (k, g) = (key.to_string(), global(env, &input)?);
        let watcher = callback(env, group, false, move |env, _| send_text(env, &k, &g))?;
        call!(
            env,
            &input,
            "android/widget/TextView",
            "addTextChangedListener",
            "(Landroid/text/TextWatcher;)V",
            &watcher
        )?;
    }
    let (k, g, dg) = (key.to_string(), global(env, &input)?, global(env, &dialog)?);
    let action = callback(env, group, false, move |env, _| {
        send_text(env, &k, &g)?;
        call!(
            env,
            &dg,
            "android/content/DialogInterface",
            "dismiss",
            "()V"
        )?;
        Ok(())
    })?;
    call!(
        env,
        &input,
        "android/widget/TextView",
        "setOnEditorActionListener",
        "(Landroid/widget/TextView$OnEditorActionListener;)V",
        &action
    )?;
    let dw = call!(
        env,
        &dialog,
        "android/app/Dialog",
        "getWindow",
        "()Landroid/view/Window;"
    )?
    .l()?;
    if !dw.is_null() {
        call!(
            env,
            &dw,
            "android/view/Window",
            "setSoftInputMode",
            "(I)V",
            5
        )?; // STATE_ALWAYS_VISIBLE
        if live {
            call!(env, &dw, "android/view/Window", "setGravity", "(I)V", 48)?; // TOP
        }
    }
    let g = global(env, &input)?;
    let show = callback(env, group, false, move |env, _| {
        call!(env, &g, "android/view/View", "requestFocus", "()Z")?;
        Ok(())
    })?;
    call!(
        env,
        &dialog,
        "android/app/Dialog",
        "setOnShowListener",
        "(Landroid/content/DialogInterface$OnShowListener;)V",
        &show
    )?;
    let gone = callback(env, group, true, move |_, _| {
        drop_group(group);
        Ok(())
    })?;
    call!(
        env,
        &dialog,
        "android/app/Dialog",
        "setOnDismissListener",
        "(Landroid/content/DialogInterface$OnDismissListener;)V",
        &gone
    )?;
    call!(env, &dialog, "android/app/Dialog", "show", "()V")?;
    Ok(())
}

fn send_text(env: &mut Env, key: &str, input: &JObject) -> Result<()> {
    let typed = call!(
        env,
        input,
        "android/widget/EditText",
        "getText",
        "()Landroid/text/Editable;"
    )?
    .l()?;
    let text = text_of(env, &typed)?;
    tell("text", json!({ "key": key, "text": text }));
    Ok(())
}

fn pick_sound(env: &mut Env, a: &JObject, current: Option<&str>) -> Result<()> {
    let action = env.new_string("android.intent.action.RINGTONE_PICKER")?;
    let i = new!(
        env,
        "android/content/Intent",
        "(Ljava/lang/String;)V",
        &action
    )?;
    put_int(env, &i, "android.intent.extra.ringtone.TYPE", 4)?; // TYPE_ALARM
    put_bool(env, &i, "android.intent.extra.ringtone.SHOW_DEFAULT", true)?;
    put_bool(env, &i, "android.intent.extra.ringtone.SHOW_SILENT", false)?;
    let default = default_alarm_uri(env)?;
    put_uri(
        env,
        &i,
        "android.intent.extra.ringtone.DEFAULT_URI",
        &default,
    )?;
    put_str(
        env,
        &i,
        "android.intent.extra.ringtone.TITLE",
        "Alarm sound",
    )?;
    let existing = match current {
        Some(c) if !c.is_empty() => uri(env, c)?,
        _ => default,
    };
    put_uri(
        env,
        &i,
        "android.intent.extra.ringtone.EXISTING_URI",
        &existing,
    )?;
    catch(env, |env| {
        call!(
            env,
            a,
            "android/app/Activity",
            "startActivityForResult",
            "(Landroid/content/Intent;I)V",
            &i,
            REQ_SOUND
        )?;
        Ok(())
    });
    Ok(())
}

fn sound_picked(env: &mut Env, ctx: &JObject, data: &JObject) -> Result<()> {
    if data.is_null() {
        return Ok(());
    }
    let key = env.new_string("android.intent.extra.ringtone.PICKED_URI")?;
    let u = call!(
        env,
        data,
        "android/content/Intent",
        "getParcelableExtra",
        "(Ljava/lang/String;)Landroid/os/Parcelable;",
        &key
    )?
    .l()?;
    let (mut picked, mut name) = (String::new(), String::new());
    let default = default_alarm_uri(env)?;
    if !u.is_null()
        && !call!(
            env,
            &u,
            "android/net/Uri",
            "equals",
            "(Ljava/lang/Object;)Z",
            &default
        )?
        .z()?
    {
        picked = text_of(env, &u)?;
        name = catch(env, |env| {
            let r = scall!(
                env,
                "android/media/RingtoneManager",
                "getRingtone",
                "(Landroid/content/Context;Landroid/net/Uri;)Landroid/media/Ringtone;",
                ctx,
                &u
            )?
            .l()?;
            if r.is_null() {
                return Ok(String::new());
            }
            let t = call!(
                env,
                &r,
                "android/media/Ringtone",
                "getTitle",
                "(Landroid/content/Context;)Ljava/lang/String;",
                ctx
            )?
            .l()?;
            jtext(env, t)
        })
        .unwrap_or_default();
    }
    tell("sound_picked", json!({ "uri": picked, "name": name }));
    Ok(())
}

fn open_url(env: &mut Env, a: &JObject, url: &str) -> Result<()> {
    if !url.starts_with("https://") {
        return Ok(());
    }
    let u = uri(env, url)?;
    let action = env.new_string("android.intent.action.VIEW")?;
    let i = new!(
        env,
        "android/content/Intent",
        "(Ljava/lang/String;Landroid/net/Uri;)V",
        &action,
        &u
    )?;
    catch(env, |env| start_activity(env, a, &i));
    Ok(())
}

// ---------------------------------------------------------------- scheduling

/// The PendingIntent that wakes OmniClock for an alarm or the timer.
fn fire<'l>(env: &mut Env<'l>, ctx: &JObject, kind: &str, id: i32) -> Result<JObject<'l>> {
    let i = intent_for(env, ctx, "AlarmReceiver")?;
    set_action(env, &i, ACTION_FIRE)?;
    put_str(env, &i, "kind", kind)?;
    put_int(env, &i, "id", id)?;
    broadcast(env, ctx, if kind == "timer" { 2 } else { 1 }, &i)
}

fn open_app<'l>(env: &mut Env<'l>, ctx: &JObject, req: i32, flags: i32) -> Result<JObject<'l>> {
    let i = intent_for(env, ctx, "MainActivity")?;
    add_flags(env, &i, NEW_TASK)?;
    open_activity(env, ctx, req, &i, flags)
}

/// Hand the next alarm and the timer to Android's AlarmManager. The core decides times.
fn reschedule(env: &mut Env, ctx: &JObject) -> Result<()> {
    let am = service(env, ctx, "alarm")?;
    if am.is_null() {
        return Ok(());
    }
    let s = ask("schedule", json!({ "now": now_ms() }));
    let at = s["alarm"]["at"].as_i64().unwrap_or(0);
    let id = s["alarm"]["id"].as_i64().unwrap_or(0) as i32;
    if at > 0 {
        let pi = fire(env, ctx, "alarm", id)?;
        // Shows the alarm icon in the status bar and wakes the phone even in Doze.
        let shown = catch(env, |env| {
            let open = open_app(env, ctx, 0, PI_FLAGS)?;
            let info = new!(
                env,
                "android/app/AlarmManager$AlarmClockInfo",
                "(JLandroid/app/PendingIntent;)V",
                at,
                &open
            )?;
            call!(
                env,
                &am,
                "android/app/AlarmManager",
                "setAlarmClock",
                "(Landroid/app/AlarmManager$AlarmClockInfo;Landroid/app/PendingIntent;)V",
                &info,
                &pi
            )?;
            Ok(())
        });
        if shown.is_none() {
            call!(
                env,
                &am,
                "android/app/AlarmManager",
                "setAndAllowWhileIdle",
                "(IJLandroid/app/PendingIntent;)V",
                RTC_WAKEUP,
                at,
                &pi
            )?;
        }
    } else {
        let pi = fire(env, ctx, "alarm", 0)?;
        call!(
            env,
            &am,
            "android/app/AlarmManager",
            "cancel",
            "(Landroid/app/PendingIntent;)V",
            &pi
        )?;
    }

    let timer_at = s["timer_at"].as_i64().unwrap_or(0);
    let tp = fire(env, ctx, "timer", 0)?;
    if timer_at > 0 {
        let exact = sdk() < 31
            || call!(
                env,
                &am,
                "android/app/AlarmManager",
                "canScheduleExactAlarms",
                "()Z"
            )?
            .z()?;
        let set = exact
            && catch(env, |env| {
                call!(
                    env,
                    &am,
                    "android/app/AlarmManager",
                    "setExactAndAllowWhileIdle",
                    "(IJLandroid/app/PendingIntent;)V",
                    RTC_WAKEUP,
                    timer_at,
                    &tp
                )?;
                Ok(())
            })
            .is_some();
        if !set {
            call!(
                env,
                &am,
                "android/app/AlarmManager",
                "setAndAllowWhileIdle",
                "(IJLandroid/app/PendingIntent;)V",
                RTC_WAKEUP,
                timer_at,
                &tp
            )?;
        }
    } else {
        call!(
            env,
            &am,
            "android/app/AlarmManager",
            "cancel",
            "(Landroid/app/PendingIntent;)V",
            &tp
        )?;
    }
    Ok(())
}

// ---------------------------------------------------------------- notifications

fn button<'l>(
    env: &mut Env<'l>,
    ctx: &JObject,
    action: &str,
    kind: &str,
    id: i32,
) -> Result<JObject<'l>> {
    let i = intent_for(env, ctx, "AlarmReceiver")?;
    set_action(env, &i, action)?;
    put_str(env, &i, "kind", kind)?;
    put_int(env, &i, "id", id)?;
    broadcast(env, ctx, java_hash(action), &i)
}

fn ring_screen<'l>(
    env: &mut Env<'l>,
    ctx: &JObject,
    kind: &str,
    id: i32,
    label: &str,
) -> Result<JObject<'l>> {
    let action = env.new_string(ACTION_RING)?;
    let i = new!(
        env,
        "android/content/Intent",
        "(Ljava/lang/String;)V",
        &action
    )?;
    let alias = env.new_string(RING_ALIAS)?;
    call!(
        env,
        &i,
        "android/content/Intent",
        "setClassName",
        "(Landroid/content/Context;Ljava/lang/String;)Landroid/content/Intent;",
        ctx,
        &alias
    )?;
    put_str(env, &i, "kind", kind)?;
    put_int(env, &i, "id", id)?;
    put_str(env, &i, "label", label)?;
    add_flags(env, &i, NEW_TASK | NO_USER_ACTION)?;
    Ok(i)
}

fn action<'l>(env: &mut Env<'l>, title: &str, pi: &JObject) -> Result<JObject<'l>> {
    let null = JObject::null();
    let t = env.new_string(title)?;
    let b = new!(
        env,
        "android/app/Notification$Action$Builder",
        "(Landroid/graphics/drawable/Icon;Ljava/lang/CharSequence;Landroid/app/PendingIntent;)V",
        &null,
        &t,
        pi
    )?;
    call!(
        env,
        &b,
        "android/app/Notification$Action$Builder",
        "build",
        "()Landroid/app/Notification$Action;"
    )?
    .l()
}

/// The notification shown while an alarm or the timer rings.
fn ringing<'l>(
    env: &mut Env<'l>,
    ctx: &JObject,
    kind: &str,
    id: i32,
    label: &str,
    time: &str,
) -> Result<JObject<'l>> {
    let timer = kind == "timer";
    let screen_intent = ring_screen(env, ctx, kind, id, label)?;
    let screen = open_activity(env, ctx, 3, &screen_intent, PI_FLAGS)?;
    let ch = env.new_string(CH_RING)?;
    let b = new!(
        env,
        "android/app/Notification$Builder",
        "(Landroid/content/Context;Ljava/lang/String;)V",
        ctx,
        &ch
    )?;
    let icon = res_id(env, ctx, "ic_stat_alarm", "drawable")?;
    let title = env.new_string(if timer { "Time's up" } else { label })?;
    let text = env.new_string(if timer { "Timer" } else { time })?;
    let category = env.new_string("alarm")?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "setSmallIcon",
        "(I)Landroid/app/Notification$Builder;",
        icon
    )?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "setContentTitle",
        "(Ljava/lang/CharSequence;)Landroid/app/Notification$Builder;",
        &title
    )?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "setContentText",
        "(Ljava/lang/CharSequence;)Landroid/app/Notification$Builder;",
        &text
    )?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "setCategory",
        "(Ljava/lang/String;)Landroid/app/Notification$Builder;",
        &category
    )?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "setVisibility",
        "(I)Landroid/app/Notification$Builder;",
        1
    )?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "setOngoing",
        "(Z)Landroid/app/Notification$Builder;",
        true
    )?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "setShowWhen",
        "(Z)Landroid/app/Notification$Builder;",
        false
    )?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "setContentIntent",
        "(Landroid/app/PendingIntent;)Landroid/app/Notification$Builder;",
        &screen
    )?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "setFullScreenIntent",
        "(Landroid/app/PendingIntent;Z)Landroid/app/Notification$Builder;",
        &screen,
        true
    )?;
    let snooze_pi = button(env, ctx, ACTION_SNOOZE, kind, id)?;
    let snooze = action(env, if timer { "+1:00" } else { "Snooze" }, &snooze_pi)?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "addAction",
        "(Landroid/app/Notification$Action;)Landroid/app/Notification$Builder;",
        &snooze
    )?;
    let dismiss_pi = button(env, ctx, ACTION_DISMISS, kind, id)?;
    let dismiss = action(env, if timer { "Stop" } else { "Dismiss" }, &dismiss_pi)?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "addAction",
        "(Landroid/app/Notification$Action;)Landroid/app/Notification$Builder;",
        &dismiss
    )?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "build",
        "()Landroid/app/Notification;"
    )?
    .l()
}

fn notify(env: &mut Env, ctx: &JObject, id: i32, n: &JObject) -> Result<()> {
    let nm = service(env, ctx, "notification")?;
    if !nm.is_null() {
        call!(
            env,
            &nm,
            "android/app/NotificationManager",
            "notify",
            "(ILandroid/app/Notification;)V",
            id,
            n
        )?;
    }
    Ok(())
}

fn missed(env: &mut Env, ctx: &JObject, label: &str) -> Result<()> {
    let open = open_app(env, ctx, 4, PI_IMMUTABLE)?;
    let ch = env.new_string(CH_MISSED)?;
    let b = new!(
        env,
        "android/app/Notification$Builder",
        "(Landroid/content/Context;Ljava/lang/String;)V",
        ctx,
        &ch
    )?;
    let icon = res_id(env, ctx, "ic_stat_alarm", "drawable")?;
    let title = env.new_string("Missed alarm")?;
    let text = env.new_string(label)?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "setSmallIcon",
        "(I)Landroid/app/Notification$Builder;",
        icon
    )?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "setContentTitle",
        "(Ljava/lang/CharSequence;)Landroid/app/Notification$Builder;",
        &title
    )?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "setContentText",
        "(Ljava/lang/CharSequence;)Landroid/app/Notification$Builder;",
        &text
    )?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "setAutoCancel",
        "(Z)Landroid/app/Notification$Builder;",
        true
    )?;
    call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "setContentIntent",
        "(Landroid/app/PendingIntent;)Landroid/app/Notification$Builder;",
        &open
    )?;
    let n = call!(
        env,
        &b,
        "android/app/Notification$Builder",
        "build",
        "()Landroid/app/Notification;"
    )?
    .l()?;
    notify(env, ctx, ID_MISSED, &n)
}

// ---------------------------------------------------------------- ringing

/// What is ringing now, and the Android objects that make the sound.
#[derive(Default)]
struct Ringer {
    ringing: bool,
    kind: String,
    id: i32,
    label: String,
    service: Option<Ref>,
    handler: Option<Ref>,
    silence: Option<Ref>,
    beep: Option<Ref>,
    player: Option<Ref>,
    tone: Option<Ref>,
    vibrator: Option<Ref>,
    focus: Option<Ref>,
    wake: Option<Ref>,
}

static RINGER: Mutex<Option<Ringer>> = Mutex::new(None);

fn with_ringer<T>(f: impl FnOnce(&mut Ringer) -> T) -> Option<T> {
    let mut g = RINGER.lock().ok()?;
    Some(f(g.get_or_insert_with(Ringer::default)))
}

fn alarm_audio<'l>(env: &mut Env<'l>) -> Result<JObject<'l>> {
    let b = new!(env, "android/media/AudioAttributes$Builder", "()V")?;
    call!(
        env,
        &b,
        "android/media/AudioAttributes$Builder",
        "setUsage",
        "(I)Landroid/media/AudioAttributes$Builder;",
        4
    )?; // USAGE_ALARM
    call!(
        env,
        &b,
        "android/media/AudioAttributes$Builder",
        "setContentType",
        "(I)Landroid/media/AudioAttributes$Builder;",
        4
    )?; // SONIFICATION
    call!(
        env,
        &b,
        "android/media/AudioAttributes$Builder",
        "build",
        "()Landroid/media/AudioAttributes;"
    )?
    .l()
}

/// Start ringing: the service plays the sound in the foreground.
fn ring(env: &mut Env, ctx: &JObject, info: &Value) -> Result<()> {
    let i = intent_for(env, ctx, "AlarmService")?;
    put_str(env, &i, "info", &info.to_string())?;
    let started = catch(env, |env| {
        call!(
            env,
            ctx,
            "android/content/Context",
            "startForegroundService",
            "(Landroid/content/Intent;)Landroid/content/ComponentName;",
            &i
        )?;
        Ok(())
    });
    if started.is_none() {
        // Android 12+ refuses this when the wake-up was not an exact alarm (exact alarms
        // switched off in settings). Still show the ringing notification.
        let kind = if info["kind"] == "timer" {
            "timer"
        } else {
            "alarm"
        };
        let n = ringing(
            env,
            ctx,
            kind,
            info["id"].as_i64().unwrap_or(0) as i32,
            info["label"].as_str().unwrap_or("Alarm"),
            info["title"].as_str().unwrap_or(""),
        )?;
        notify(env, ctx, ID_RINGING, &n)?;
    }
    Ok(())
}

fn stop_ringing(env: &mut Env, ctx: &JObject) -> Result<()> {
    let i = intent_for(env, ctx, "AlarmService")?;
    catch(env, |env| {
        call!(
            env,
            ctx,
            "android/content/Context",
            "stopService",
            "(Landroid/content/Intent;)Z",
            &i
        )?;
        Ok(())
    });
    let nm = service(env, ctx, "notification")?;
    if !nm.is_null() {
        call!(
            env,
            &nm,
            "android/app/NotificationManager",
            "cancel",
            "(I)V",
            ID_RINGING
        )?;
    }
    Ok(())
}

/// `AlarmService.onStartCommand`.
fn service_start(env: &mut Env, svc: &JObject, intent: &JObject) -> Result<()> {
    let info: Value = if intent.is_null() {
        json!({})
    } else {
        serde_json::from_str(&get_str(env, intent, "info")?).unwrap_or(json!({}))
    };
    let mut guard = RINGER.lock().map_err(|_| Error::NullPtr("ringer"))?;
    let r = guard.get_or_insert_with(Ringer::default);
    r.service = Some(global(env, svc)?);
    stop_sound(env, svc, r);
    let kind = if info["kind"] == "timer" {
        "timer"
    } else {
        "alarm"
    };
    let id = info["id"].as_i64().unwrap_or(0) as i32;
    if r.ringing && (kind != r.kind || id != r.id) {
        // Something else starts ringing while this one still rings: this one ends like
        // an unanswered ring, so it is not left half-finished.
        tell("dismiss", json!({ "kind": r.kind, "id": r.id }));
        if r.kind == "alarm" {
            let label = r.label.clone();
            catch(env, |env| missed(env, svc, &label));
        }
    }
    r.ringing = true;
    r.kind = kind.to_string();
    r.id = id;
    r.label = info["label"].as_str().unwrap_or("Alarm").to_string();

    let n = ringing(
        env,
        svc,
        kind,
        id,
        &r.label,
        info["title"].as_str().unwrap_or(""),
    )?;
    if sdk() >= 29 {
        call!(
            env,
            svc,
            "android/app/Service",
            "startForeground",
            "(ILandroid/app/Notification;I)V",
            ID_RINGING,
            &n,
            2
        )?; // MEDIA_PLAYBACK
    } else {
        call!(
            env,
            svc,
            "android/app/Service",
            "startForeground",
            "(ILandroid/app/Notification;)V",
            ID_RINGING,
            &n
        )?;
    }

    let silence = info["silence_minutes"].as_i64().unwrap_or(10).clamp(1, 60);
    catch(env, |env| {
        let pm = service(env, svc, "power")?;
        let tag = env.new_string("OmniClock:ring")?;
        let wl = call!(
            env,
            &pm,
            "android/os/PowerManager",
            "newWakeLock",
            "(ILjava/lang/String;)Landroid/os/PowerManager$WakeLock;",
            1,
            &tag
        )?
        .l()?;
        call!(
            env,
            &wl,
            "android/os/PowerManager$WakeLock",
            "acquire",
            "(J)V",
            (silence + 1) * 60_000
        )?;
        r.wake = Some(global(env, &wl)?);
        Ok(())
    });
    let ringtone = info["ringtone"].as_str().unwrap_or("").to_string();
    catch(env, |env| play(env, svc, r, &ringtone));
    if info["vibrate"].as_bool().unwrap_or(true) {
        catch(env, |env| vibrate(env, svc, r));
    }
    // If the app is open, it shows its own ringing screen.
    tell(
        "ring_ui",
        json!({ "kind": r.kind, "id": r.id, "label": r.label }),
    );
    let handler = ensure_handler(env, r)?;
    if r.silence.is_none() {
        let cb = callback(env, 0, false, |env, _| silence_by_itself(env))?;
        r.silence = Some(global(env, &cb)?);
    }
    if let Some(cb) = &r.silence {
        let cb = env.new_local_ref(cb)?;
        call!(
            env,
            &handler,
            "android/os/Handler",
            "postDelayed",
            "(Ljava/lang/Runnable;J)Z",
            &cb,
            silence * 60_000
        )?;
    }
    Ok(())
}

fn ensure_handler<'l>(env: &mut Env<'l>, r: &mut Ringer) -> Result<JObject<'l>> {
    if r.handler.is_none() {
        let looper = scall!(
            env,
            "android/os/Looper",
            "getMainLooper",
            "()Landroid/os/Looper;"
        )?
        .l()?;
        let h = new!(env, "android/os/Handler", "(Landroid/os/Looper;)V", &looper)?;
        r.handler = Some(global(env, &h)?);
    }
    match &r.handler {
        Some(h) => env.new_local_ref(h),
        None => Err(Error::NullPtr("handler")),
    }
}

/// Nobody answered within the silence time: stop and count it as missed.
fn silence_by_itself(env: &mut Env) -> Result<()> {
    let (svc, kind, id, label) =
        match with_ringer(|r| (r.service.take(), r.kind.clone(), r.id, r.label.clone())) {
            Some((Some(svc), kind, id, label)) => (svc, kind, id, label),
            _ => return Ok(()),
        };
    tell("dismiss", json!({ "kind": kind, "id": id }));
    tell("ring_close", json!({}));
    if kind == "alarm" {
        catch(env, |env| missed(env, &svc, &label));
    }
    catch(env, |env| reschedule(env, &svc));
    call!(env, &svc, "android/app/Service", "stopSelf", "()V")?;
    Ok(())
}

fn play(env: &mut Env, ctx: &JObject, r: &mut Ringer, ringtone: &str) -> Result<()> {
    let audio = alarm_audio(env)?;
    catch(env, |env| {
        let am = service(env, ctx, "audio")?;
        let b = new!(env, "android/media/AudioFocusRequest$Builder", "(I)V", 2)?; // GAIN_TRANSIENT
        call!(
            env,
            &b,
            "android/media/AudioFocusRequest$Builder",
            "setAudioAttributes",
            "(Landroid/media/AudioAttributes;)Landroid/media/AudioFocusRequest$Builder;",
            &audio
        )?;
        let focus = call!(
            env,
            &b,
            "android/media/AudioFocusRequest$Builder",
            "build",
            "()Landroid/media/AudioFocusRequest;"
        )?
        .l()?;
        call!(
            env,
            &am,
            "android/media/AudioManager",
            "requestAudioFocus",
            "(Landroid/media/AudioFocusRequest;)I",
            &focus
        )?;
        r.focus = Some(global(env, &focus)?);
        Ok(())
    });
    let mut choices = Vec::new();
    if !ringtone.is_empty() {
        choices.extend(catch(env, |env| uri(env, ringtone)));
    }
    choices.extend(catch(env, |env| {
        scall!(
            env,
            "android/media/RingtoneManager",
            "getActualDefaultRingtoneUri",
            "(Landroid/content/Context;I)Landroid/net/Uri;",
            ctx,
            4
        )?
        .l()
    }));
    choices.extend(catch(env, default_alarm_uri));
    choices.extend(catch(env, |env| {
        scall!(
            env,
            "android/media/RingtoneManager",
            "getDefaultUri",
            "(I)Landroid/net/Uri;",
            1
        )?
        .l()
    }));
    for u in choices.iter().filter(|u| !u.is_null()) {
        let p = new!(env, "android/media/MediaPlayer", "()V")?;
        let ok = catch(env, |env| {
            call!(
                env,
                &p,
                "android/media/MediaPlayer",
                "setAudioAttributes",
                "(Landroid/media/AudioAttributes;)V",
                &audio
            )?;
            call!(
                env,
                &p,
                "android/media/MediaPlayer",
                "setDataSource",
                "(Landroid/content/Context;Landroid/net/Uri;)V",
                ctx,
                u
            )?;
            call!(
                env,
                &p,
                "android/media/MediaPlayer",
                "setLooping",
                "(Z)V",
                true
            )?;
            call!(env, &p, "android/media/MediaPlayer", "prepare", "()V")?;
            call!(env, &p, "android/media/MediaPlayer", "start", "()V")?;
            Ok(())
        });
        if ok.is_some() {
            r.player = Some(global(env, &p)?);
            break;
        }
        catch(env, |env| {
            call!(env, &p, "android/media/MediaPlayer", "release", "()V").map(|_| ())
        });
    }
    if r.player.is_none() {
        // No sound file can be read (for example before the first unlock): beep instead.
        catch(env, |env| {
            let tone = new!(env, "android/media/ToneGenerator", "(II)V", 4, 100)?; // STREAM_ALARM, MAX_VOLUME
            r.tone = Some(global(env, &tone)?);
            beep(env, r)
        });
    }
    Ok(())
}

fn beep(env: &mut Env, r: &mut Ringer) -> Result<()> {
    let Some(tone) = &r.tone else {
        return Ok(());
    };
    call!(
        env,
        tone,
        "android/media/ToneGenerator",
        "startTone",
        "(II)Z",
        93,
        600
    )?; // CDMA_ALERT_CALL_GUARD
    let handler = ensure_handler(env, r)?;
    if r.beep.is_none() {
        let cb = callback(env, 0, false, |env, _| {
            let mut guard = RINGER.lock().map_err(|_| Error::NullPtr("ringer"))?;
            match guard.as_mut() {
                Some(r) => beep(env, r),
                None => Ok(()),
            }
        })?;
        r.beep = Some(global(env, &cb)?);
    }
    if let Some(cb) = &r.beep {
        let cb = env.new_local_ref(cb)?;
        call!(
            env,
            &handler,
            "android/os/Handler",
            "postDelayed",
            "(Ljava/lang/Runnable;J)Z",
            &cb,
            1200i64
        )?;
    }
    Ok(())
}

fn vibrate(env: &mut Env, ctx: &JObject, r: &mut Ringer) -> Result<()> {
    let v = if sdk() >= 31 {
        let vm = service(env, ctx, "vibrator_manager")?;
        if vm.is_null() {
            return Ok(());
        }
        call!(
            env,
            &vm,
            "android/os/VibratorManager",
            "getDefaultVibrator",
            "()Landroid/os/Vibrator;"
        )?
        .l()?
    } else {
        service(env, ctx, "vibrator")?
    };
    if v.is_null() || !call!(env, &v, "android/os/Vibrator", "hasVibrator", "()Z")?.z()? {
        return Ok(());
    }
    let pattern = env.new_long_array(3)?;
    pattern.set_region(env, 0, &[0, 700, 500])?;
    let effect = scall!(
        env,
        "android/os/VibrationEffect",
        "createWaveform",
        "([JI)Landroid/os/VibrationEffect;",
        &pattern,
        0
    )?
    .l()?;
    let audio = alarm_audio(env)?;
    call!(
        env,
        &v,
        "android/os/Vibrator",
        "vibrate",
        "(Landroid/os/VibrationEffect;Landroid/media/AudioAttributes;)V",
        &effect,
        &audio
    )?;
    r.vibrator = Some(global(env, &v)?);
    Ok(())
}

fn stop_sound(env: &mut Env, ctx: &JObject, r: &mut Ringer) {
    if let Some(h) = &r.handler {
        let null = JObject::null();
        catch(env, |env| {
            call!(
                env,
                h,
                "android/os/Handler",
                "removeCallbacksAndMessages",
                "(Ljava/lang/Object;)V",
                &null
            )
            .map(|_| ())
        });
    }
    if let Some(p) = r.player.take() {
        catch(env, |env| {
            call!(env, &p, "android/media/MediaPlayer", "stop", "()V").map(|_| ())
        });
        catch(env, |env| {
            call!(env, &p, "android/media/MediaPlayer", "release", "()V").map(|_| ())
        });
    }
    if let Some(t) = r.tone.take() {
        catch(env, |env| {
            call!(env, &t, "android/media/ToneGenerator", "release", "()V").map(|_| ())
        });
    }
    if let Some(v) = r.vibrator.take() {
        catch(env, |env| {
            call!(env, &v, "android/os/Vibrator", "cancel", "()V").map(|_| ())
        });
    }
    if let Some(f) = r.focus.take() {
        catch(env, |env| {
            let am = service(env, ctx, "audio")?;
            let f = env.new_local_ref(&f)?;
            call!(
                env,
                &am,
                "android/media/AudioManager",
                "abandonAudioFocusRequest",
                "(Landroid/media/AudioFocusRequest;)I",
                &f
            )?;
            Ok(())
        });
    }
    if let Some(w) = r.wake.take() {
        catch(env, |env| {
            if call!(env, &w, "android/os/PowerManager$WakeLock", "isHeld", "()Z")?.z()? {
                call!(
                    env,
                    &w,
                    "android/os/PowerManager$WakeLock",
                    "release",
                    "()V"
                )?;
            }
            Ok(())
        });
    }
}

/// `AlarmService.onDestroy`.
fn service_destroy(env: &mut Env, svc: &JObject) -> Result<()> {
    if let Ok(mut guard) = RINGER.lock() {
        let r = guard.get_or_insert_with(Ringer::default);
        stop_sound(env, svc, r);
        r.ringing = false;
        r.service = None;
    }
    call!(env, svc, "android/app/Service", "stopForeground", "(I)V", 1)?; // REMOVE
    Ok(())
}

// ---------------------------------------------------------------- broadcasts

/// An alarm or the timer went off, or a button on the ringing notification was pressed.
fn alarm_received(env: &mut Env, ctx: &JObject, intent: &JObject) -> Result<()> {
    if !intent.is_null() {
        let action = call!(
            env,
            intent,
            "android/content/Intent",
            "getAction",
            "()Ljava/lang/String;"
        )?
        .l()?;
        let action = jtext(env, action)?;
        let kind = if get_str(env, intent, "kind")? == "timer" {
            "timer"
        } else {
            "alarm"
        };
        let id = get_int(env, intent, "id")?;
        if action == ACTION_FIRE {
            let info = ask("fired", json!({ "kind": kind, "id": id, "now": now_ms() }));
            if info["ring"].as_bool().unwrap_or(false) {
                ring(env, ctx, &info)?;
            }
        } else if action == ACTION_DISMISS || action == ACTION_SNOOZE {
            let cmd = if action == ACTION_DISMISS {
                "dismiss"
            } else {
                "snooze"
            };
            tell(cmd, json!({ "kind": kind, "id": id }));
            tell("ring_close", json!({}));
            stop_ringing(env, ctx)?;
        }
    }
    reschedule(env, ctx)
}

// ---------------------------------------------------------------- widgets

fn widget_ids(env: &mut Env, ctx: &JObject, m: &JObject, class: &str) -> Result<Vec<i32>> {
    let name = env.new_string(format!("{PKG}.{class}"))?;
    let cn = new!(
        env,
        "android/content/ComponentName",
        "(Landroid/content/Context;Ljava/lang/String;)V",
        ctx,
        &name
    )?;
    let arr = call!(
        env,
        m,
        "android/appwidget/AppWidgetManager",
        "getAppWidgetIds",
        "(Landroid/content/ComponentName;)[I",
        &cn
    )?
    .l()?;
    if arr.is_null() {
        return Ok(Vec::new());
    }
    let arr: JIntArray = env.cast_local::<JIntArray>(arr)?;
    let mut ids = vec![0; arr.len(env)?];
    arr.get_region(env, 0, &mut ids)?;
    Ok(ids)
}

fn widget_option(env: &mut Env, m: &JObject, id: i32, key: &str, fallback: i32) -> Result<i32> {
    let o = call!(
        env,
        m,
        "android/appwidget/AppWidgetManager",
        "getAppWidgetOptions",
        "(I)Landroid/os/Bundle;",
        id
    )?
    .l()?;
    if o.is_null() {
        return Ok(fallback);
    }
    let k = env.new_string(key)?;
    let v = call!(
        env,
        &o,
        "android/os/BaseBundle",
        "getInt",
        "(Ljava/lang/String;I)I",
        &k,
        0
    )?
    .i()?;
    Ok(if v > 0 { v } else { fallback })
}

/// Dot-matrix pixels from the core as an Android Bitmap.
fn bitmap<'l>(env: &mut Env<'l>, img: dots::Image) -> Result<JObject<'l>> {
    let (w, h) = (img.width as i32, img.height as i32);
    if w <= 0 || h <= 0 || img.argb.len() < (w * h) as usize {
        return Ok(JObject::null());
    }
    let arr = env.new_int_array(img.argb.len())?;
    let px: Vec<jint> = img.argb.iter().map(|&p| p as jint).collect();
    arr.set_region(env, 0, &px)?;
    let cfg = sfield!(
        env,
        "android/graphics/Bitmap$Config",
        "ARGB_8888",
        "Landroid/graphics/Bitmap$Config;"
    )?
    .l()?;
    scall!(
        env,
        "android/graphics/Bitmap",
        "createBitmap",
        "([IIIIILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;",
        &arr,
        0,
        w,
        w,
        h,
        &cfg
    )?
    .l()
}

fn date_text(env: &mut Env, pattern: &str, cal: &JObject) -> Result<String> {
    let p = env.new_string(pattern)?;
    let s = scall!(
        env,
        "android/text/format/DateFormat",
        "format",
        "(Ljava/lang/CharSequence;Ljava/util/Calendar;)Ljava/lang/CharSequence;",
        &p,
        cal
    )?
    .l()?;
    text_of(env, &s)
}

/// Home-screen widgets. The time is drawn by the core as dot-matrix pixels, so it looks
/// the same on launchers that ignore app fonts, and is refreshed every minute.
fn update_widgets(env: &mut Env, ctx: &JObject) -> Result<()> {
    let m = scall!(
        env,
        "android/appwidget/AppWidgetManager",
        "getInstance",
        "(Landroid/content/Context;)Landroid/appwidget/AppWidgetManager;",
        ctx
    )?
    .l()?;
    if m.is_null() {
        return Ok(());
    }
    let digital = widget_ids(env, ctx, &m, "DigitalWidget")?;
    let vertical = widget_ids(env, ctx, &m, "VerticalWidget")?;
    let analog = widget_ids(env, ctx, &m, "AnalogWidget")?;
    if digital.is_empty() && vertical.is_empty() && analog.is_empty() {
        return Ok(());
    }
    let cal = scall!(
        env,
        "java/util/Calendar",
        "getInstance",
        "()Ljava/util/Calendar;"
    )?
    .l()?;
    let hour = call!(env, &cal, "java/util/Calendar", "get", "(I)I", 11)?.i()?; // HOUR_OF_DAY
    let minute = call!(env, &cal, "java/util/Calendar", "get", "(I)I", 12)?.i()?;
    let is24 = scall!(
        env,
        "android/text/format/DateFormat",
        "is24HourFormat",
        "(Landroid/content/Context;)Z",
        ctx
    )?
    .z()?;
    let dark = system_night(env, ctx)?;
    let ink: u32 = if dark { 0xffff_ffff } else { 0xff11_1111 };
    let red = if dark { RED_DARK } else { RED_LIGHT };
    let h12 = if hour % 12 == 0 { 12 } else { hour % 12 };
    let mm = format!("{minute:02}");
    let hh = if is24 {
        format!("{hour:02}")
    } else {
        format!("{h12:02}")
    };
    let date = date_text(env, "EEEE, MMMM d", &cal)?;
    let short_date = date_text(env, "EEE, MMM d", &cal)?;
    let ampm = if hour < 12 { "AM" } else { "PM" };
    let scale = density(env, ctx)?;
    let px = |dp: f32| (dp * scale).round();
    let pkg = package_name(env, ctx)?;
    let root = res_id(env, ctx, "root", "id")?;

    for id in digital {
        env.with_local_frame(32, |env| -> Result<()> {
            let v = remote_views(env, ctx, &pkg, "widget_digital")?;
            let time = format!("{}:{mm}", if is24 { hh.clone() } else { h12.to_string() });
            let height = px(
                (widget_option(env, &m, id, "appWidgetMaxHeight", 110)? as f32 * 0.5)
                    .clamp(36.0, 120.0),
            );
            let colon = time.find(':').map_or(0, |i| i + 1);
            let b = bitmap(env, dots::render_text(&time, height, ink, colon, red))?;
            let (t, d, a) = (
                res_id(env, ctx, "time", "id")?,
                res_id(env, ctx, "date", "id")?,
                res_id(env, ctx, "ampm", "id")?,
            );
            set_bitmap(env, &v, t, &b)?;
            let spoken = if is24 {
                time.clone()
            } else {
                format!("{time} {ampm}")
            };
            set_description(env, &v, t, &spoken)?;
            set_text(env, &v, d, &date, ink)?;
            set_text(env, &v, a, ampm, ink)?;
            call!(
                env,
                &v,
                "android/widget/RemoteViews",
                "setViewVisibility",
                "(II)V",
                a,
                if is24 { 8 } else { 0 }
            )?; // GONE : VISIBLE
            finish_widget(env, ctx, &m, &v, root, id)
        })?;
    }
    for id in vertical {
        env.with_local_frame(32, |env| -> Result<()> {
            let v = remote_views(env, ctx, &pkg, "widget_vertical")?;
            let height = px(
                (widget_option(env, &m, id, "appWidgetMaxHeight", 170)? as f32 * 0.3)
                    .clamp(28.0, 90.0),
            );
            let (hi, mi, d) = (
                res_id(env, ctx, "hours", "id")?,
                res_id(env, ctx, "minutes", "id")?,
                res_id(env, ctx, "date", "id")?,
            );
            let hb = bitmap(env, dots::render_text(&hh, height, ink, 2, ink))?;
            set_bitmap(env, &v, hi, &hb)?;
            let mb = bitmap(env, dots::render_text(&mm, height, red, 0, red))?;
            set_bitmap(env, &v, mi, &mb)?;
            set_description(env, &v, hi, &format!("{hh}:{mm}"))?;
            set_text(
                env,
                &v,
                d,
                &short_date,
                if dark { 0xffcf_cfd2 } else { 0xff44_4448 },
            )?;
            finish_widget(env, ctx, &m, &v, root, id)
        })?;
    }
    for id in analog {
        env.with_local_frame(32, |env| -> Result<()> {
            let v = remote_views(env, ctx, &pkg, "widget_analog")?;
            let hd = widget_option(env, &m, id, "appWidgetMaxHeight", 150)?;
            let wd = widget_option(env, &m, id, "appWidgetMinWidth", 150)?;
            let size = px(hd.min(wd).clamp(80, 260) as f32) as u32;
            let dial = res_id(env, ctx, "dial", "id")?;
            let b = bitmap(
                env,
                dots::render_analog(size, hour as u32, minute as u32, ink, red),
            )?;
            set_bitmap(env, &v, dial, &b)?;
            set_description(env, &v, dial, &format!("{hh}:{mm}"))?;
            finish_widget(env, ctx, &m, &v, root, id)
        })?;
    }
    schedule_tick(env, ctx)
}

fn remote_views<'l>(
    env: &mut Env<'l>,
    ctx: &JObject,
    pkg: &str,
    layout: &str,
) -> Result<JObject<'l>> {
    let id = res_id(env, ctx, layout, "layout")?;
    let p = env.new_string(pkg)?;
    new!(
        env,
        "android/widget/RemoteViews",
        "(Ljava/lang/String;I)V",
        &p,
        id
    )
}

fn set_bitmap(env: &mut Env, v: &JObject, id: i32, b: &JObject) -> Result<()> {
    call!(
        env,
        v,
        "android/widget/RemoteViews",
        "setImageViewBitmap",
        "(ILandroid/graphics/Bitmap;)V",
        id,
        b
    )?;
    Ok(())
}

fn set_description(env: &mut Env, v: &JObject, id: i32, text: &str) -> Result<()> {
    let t = env.new_string(text)?;
    call!(
        env,
        v,
        "android/widget/RemoteViews",
        "setContentDescription",
        "(ILjava/lang/CharSequence;)V",
        id,
        &t
    )?;
    Ok(())
}

fn set_text(env: &mut Env, v: &JObject, id: i32, text: &str, color: u32) -> Result<()> {
    let t = env.new_string(text)?;
    call!(
        env,
        v,
        "android/widget/RemoteViews",
        "setTextViewText",
        "(ILjava/lang/CharSequence;)V",
        id,
        &t
    )?;
    call!(
        env,
        v,
        "android/widget/RemoteViews",
        "setTextColor",
        "(II)V",
        id,
        color as i32
    )?;
    Ok(())
}

fn finish_widget(
    env: &mut Env,
    ctx: &JObject,
    m: &JObject,
    v: &JObject,
    root: i32,
    id: i32,
) -> Result<()> {
    let open = open_app(env, ctx, 10, PI_FLAGS)?;
    call!(
        env,
        v,
        "android/widget/RemoteViews",
        "setOnClickPendingIntent",
        "(ILandroid/app/PendingIntent;)V",
        root,
        &open
    )?;
    call!(
        env,
        m,
        "android/appwidget/AppWidgetManager",
        "updateAppWidget",
        "(ILandroid/widget/RemoteViews;)V",
        id,
        v
    )?;
    Ok(())
}

/// Refresh at the start of the next minute. Not a wake-up alarm: it waits for the screen.
fn schedule_tick(env: &mut Env, ctx: &JObject) -> Result<()> {
    let am = service(env, ctx, "alarm")?;
    if am.is_null() {
        return Ok(());
    }
    let i = intent_for(env, ctx, "WidgetTicker")?;
    let pi = broadcast(env, ctx, 20, &i)?;
    let next = (now_ms() / 60_000 + 1) * 60_000;
    let exact = catch(env, |env| {
        call!(
            env,
            &am,
            "android/app/AlarmManager",
            "setExact",
            "(IJLandroid/app/PendingIntent;)V",
            RTC,
            next,
            &pi
        )?;
        Ok(())
    });
    if exact.is_none() {
        call!(
            env,
            &am,
            "android/app/AlarmManager",
            "set",
            "(IJLandroid/app/PendingIntent;)V",
            RTC,
            next,
            &pi
        )?;
    }
    Ok(())
}

// ---------------------------------------------------------------- the screens' host

/// What the Rust screens ask of Android. Runs on Android's main thread.
pub struct JavaHost;

impl crate::Host for JavaHost {
    fn reschedule(&self) {
        on_ui(reschedule);
    }
    fn pick_sound(&self, current: Option<&str>) {
        let current = current.map(str::to_owned);
        on_ui(move |env, a| pick_sound(env, a, current.as_deref()));
    }
    fn open_url(&self, url: &str) {
        let url = url.to_owned();
        on_ui(move |env, a| open_url(env, a, &url));
    }
    fn stop_ringing(&self) {
        on_ui(|env, a| {
            stop_ringing(env, a)?;
            show_over_lock_screen(env, a, false)
        });
    }
    fn theme(&self, dark: bool) {
        on_ui(move |env, a| apply_bars(env, a, dark));
    }
    fn exit(&self) {
        on_ui(|env, a| {
            call!(
                env,
                a,
                "android/app/Activity",
                "moveTaskToBack",
                "(Z)Z",
                true
            )?;
            Ok(())
        });
    }
    fn edit_text(&self, key: &str, title: &str, text: &str, max: usize, live: bool) {
        let (key, title, text) = (key.to_owned(), title.to_owned(), text.to_owned());
        on_ui(move |env, a| edit_text(env, a, &key, &title, &text, max, live));
    }
}

// ---------------------------------------------------------------- entry points

/// Run a native method's body. Errors are logged and any Java exception is cleared, so
/// a failure here never crashes the app.
fn entry<'l, T: Default>(
    mut unowned: EnvUnowned<'l>,
    f: impl FnOnce(&mut Env<'l>) -> Result<T>,
) -> T {
    unowned
        .with_env(|env| -> Result<T> {
            let r = f(env);
            clear(env);
            Ok(r.unwrap_or_default())
        })
        .resolve::<LogErrorAndDefault>()
}

/// `Native.start(Context)`: Application.onCreate.
#[no_mangle]
pub extern "system" fn Java_app_omniclock_Native_start<'l>(
    unowned: EnvUnowned<'l>,
    _class: JClass<'l>,
    ctx: JObject<'l>,
) {
    entry(unowned, |env| start(env, &ctx));
}

/// `Native.activity(Activity, int event, int code, int result, Intent)`.
#[no_mangle]
pub extern "system" fn Java_app_omniclock_Native_activity<'l>(
    unowned: EnvUnowned<'l>,
    _class: JClass<'l>,
    a: JObject<'l>,
    event: jint,
    code: jint,
    result: jint,
    intent: JObject<'l>,
) {
    entry(unowned, |env| {
        activity(env, &a, event, code, result, &intent)
    });
}

/// `Native.service(Service, Intent, boolean destroy)`: onStartCommand or onDestroy.
#[no_mangle]
pub extern "system" fn Java_app_omniclock_Native_service<'l>(
    unowned: EnvUnowned<'l>,
    _class: JClass<'l>,
    svc: JObject<'l>,
    intent: JObject<'l>,
    destroy: jboolean,
) -> jint {
    entry(unowned, |env| {
        if destroy {
            service_destroy(env, &svc)?;
        } else {
            start(env, &svc)?;
            if catch(env, |env| service_start(env, &svc, &intent)).is_none() {
                // Without its notification the service may not run: end it cleanly.
                catch(env, |env| {
                    call!(env, &svc, "android/app/Service", "stopSelf", "()V").map(|_| ())
                });
            }
        }
        Ok(2) // START_NOT_STICKY
    })
}

/// `Native.receive(Context, Intent, int from)`: broadcast receivers and widget updates.
#[no_mangle]
pub extern "system" fn Java_app_omniclock_Native_receive<'l>(
    unowned: EnvUnowned<'l>,
    _class: JClass<'l>,
    ctx: JObject<'l>,
    intent: JObject<'l>,
    from: jint,
) {
    entry(unowned, |env| {
        start(env, &ctx)?;
        match from {
            FROM_ALARM => alarm_received(env, &ctx, &intent),
            FROM_BOOT => {
                // After a reboot, an update, or a clock or time zone change.
                catch(env, |env| reschedule(env, &ctx));
                update_widgets(env, &ctx)
            }
            FROM_WIDGETS => update_widgets(env, &ctx),
            _ => Ok(()),
        }
    });
}

/// `Native.callback(long id, Object arg)`: a Callback or BackCallback was called.
#[no_mangle]
pub extern "system" fn Java_app_omniclock_Native_callback<'l>(
    unowned: EnvUnowned<'l>,
    _class: JClass<'l>,
    id: jlong,
    arg: JObject<'l>,
) {
    entry(unowned, |env| run_callback(env, id, &arg));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_string_hash() {
        // Same values as Java's "app.omniclock.DISMISS".hashCode() etc.
        assert_eq!(java_hash(""), 0);
        assert_eq!(java_hash("a"), 97);
        assert_eq!(java_hash("ab"), 97 * 31 + 98);
        let long = "app.omniclock.DISMISS";
        let expect = long
            .chars()
            .fold(0i64, |h, c| (h * 31 + c as i64) & 0xffff_ffff);
        assert_eq!(java_hash(long) as u32 as i64, expect);
    }

    #[test]
    fn callbacks_are_forgotten_with_their_group() {
        let g = new_group();
        CALLBACKS
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(
                -5,
                Entry {
                    run: Box::new(|_, _| Ok(())),
                    once: false,
                    group: g,
                },
            );
        drop_group(g);
        assert!(!CALLBACKS
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .contains_key(&-5));
    }
}
