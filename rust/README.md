# OmniClock 2 (Rust)

This folder is OmniClock 2, the Rust version of OmniClock (2.0.0 and newer). It has the same package name and signing key as 1.x, so it installs over 1.x and keeps your alarms. The 1.x Java app is no longer in the repository; its code is under the `v1.0.1` tag.

Every change builds a signed test APK on GitHub Actions (artifact `OmniClock-rust` on the [OmniClock 2 (Rust) workflow](https://github.com/andrasulthan-alt/OmniClock/actions/workflows/rust.yml)). Publishing a Release tagged `v2.*` builds the APK again and attaches it with its `.sha256` file.

## What is where

| Folder | Language | What it does |
|---|---|---|
| `core/` | Rust | Alarms and when they ring next (repeat days, snooze, skip next, daylight saving), timer, stopwatch, world clock, the saved file, importing 1.x alarms, and the dot-matrix drawing for widgets. |
| `app/` | Rust + Slint | Every screen: Alarm, Clock, Timer, Stopwatch, alarm editor, city search, settings and the ringing screen. On Android, `src/android.rs` draws them with Slint's software renderer straight into the window and handles touch and Back; no GPU renderer is shipped, which keeps the APK about 4 MB. |
| `app/src/droid.rs` | Rust | Everything else on Android, through JNI: AlarmManager, the alarm sound and vibration, notifications, the home-screen widgets, the window and its bars, the text box and the sound picker. |
| `android/` | Java (under 300 lines) | Entry points only: the Activity, the alarm Service, the broadcast receivers and the widget providers. Android starts apps through Java classes, so each of these is a few lines that hand over to `droid.rs`. |

The Java classes cannot go away entirely: Android only starts activities, services, alarm receivers and widgets that are Java classes. They hold no logic. Each calls one of five native functions in `Native.java` (`start`, `activity`, `service`, `receive`, `callback`), and Rust does the rest.

JNI calls are not checked by the Rust compiler, so `tools/jni-check` checks every Android class, method and signature that `droid.rs` uses against the Android SDK. It runs on every build, together with a check that the library exports the five native functions.

## Safety

- No internet permission. The app cannot send anything anywhere.
- No third-party Android libraries, only the Android framework.
- Settings and alarms live in one JSON file in device-protected storage, so alarms still ring after a reboot, before the phone is unlocked. Each save goes to a temporary file that then replaces the old one, so a dead battery never leaves a broken file.
- Bad or tampered data falls back to safe values: times are clamped, labels are limited to 60 characters, and only Android sound addresses (`content://…`) are accepted.
- `allowBackup` is off, so alarms are not copied to anyone's cloud.

## Android 12 and newer

OmniClock 2 runs on Android 8 and newer, and is built for Android 12 to 17 (API 31 to 37):

- Alarms use `setAlarmClock`, so they ring on time in Doze and show the alarm icon in the status bar. On Android 12 it uses the exact-alarm permission that is granted at install; on 13 and newer it uses `USE_EXACT_ALARM`.
- If exact alarms are switched off in the phone's settings, the alarm still shows its ringing notification instead of failing silently.
- A late wake-up (some phones deliver alarms a few minutes late) still rings, up to 30 minutes late. The same alarm never rings twice for one wake-up.
- Notifications are asked for on Android 13 and newer. On Android 14 and newer, the app asks once for the full-screen permission that shows the ringing screen over the lock screen.
- The Back gesture works with the new system back on Android 13 and newer: it closes the open screen first, then leaves the app.
- The ringing screen can only be opened by OmniClock's own notification, not by other apps.
- The screens draw edge to edge and keep clear of the status bar, the navigation bar and the camera cutout. Text is typed in Android's own text box, so every keyboard and language works.

## Build

```sh
pip install fonttools
curl -L -o /tmp/doto.ttf "https://raw.githubusercontent.com/google/fonts/main/ofl/doto/Doto%5BROND,wght%5D.ttf"
python assets/make-font.py /tmp/doto.ttf assets/doto.ttf
curl -L -o /tmp/inter.ttf "https://raw.githubusercontent.com/google/fonts/main/ofl/inter/Inter%5Bopsz,wght%5D.ttf"
python assets/make-sans.py /tmp/inter.ttf assets

cargo test --workspace --features omniclock-app/shots
cargo run -p omniclock-app --features shots --bin omniclock-shots -- shots   # pictures of every screen
```

The APK is built by `.github/workflows/rust.yml`: `cargo ndk` builds `libomniclock.so` for arm64, then Gradle packs it with the Java entry classes and signs it with the OmniClock key. Building it needs the Android NDK (`ANDROID_NDK_HOME`) for the library and the Android SDK with JDK 17 or newer for Gradle.

## Credits

Based on [Clock](https://github.com/BlackyHawky/Clock) by BlackyHawky (GPL-3.0). UI made with [Slint](https://slint.dev) (GPL-3.0). Doto font by Óliver Lalan and Inter by Rasmus Andersson (SIL Open Font License 1.1).
