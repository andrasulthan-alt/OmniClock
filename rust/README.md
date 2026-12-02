# OmniClock 2 (Rust)

This folder is the next version of OmniClock, rewritten in Rust. Version 1.x (the Java app in `../app`) keeps shipping until this one does everything 1.x does. It will then be released as 2.0.

## What is where

| Folder | Language | What it does |
|---|---|---|
| `core/` | Rust | Alarms and when they ring next (repeat days, snooze, skip next, daylight saving), timer, stopwatch, world clock, the saved file, importing 1.x alarms, and the dot-matrix drawing for widgets. |
| `app/` | Rust + Slint | Every screen: Alarm, Clock, Timer, Stopwatch, alarm editor, city search, settings and the ringing screen. |
| `android/` | Java (under 1,000 lines) | Only the things Android offers to Java alone: AlarmManager, the alarm sound and vibration, notifications, home-screen widgets and starting after a reboot. Every decision is made in Rust. |

The Java side and Rust talk through three native functions (`Native.call`, `Native.renderText`, `Native.renderAnalog`). Data crosses as JSON text, and Rust checks every value again before using it.

## Safety

- No internet permission. The app cannot send anything anywhere.
- No third-party Android libraries, only the Android framework.
- Settings and alarms live in one JSON file in device-protected storage, so alarms still ring after a reboot, before the phone is unlocked. Each save goes to a temporary file that then replaces the old one, so a dead battery never leaves a broken file.
- Bad or tampered data falls back to safe values: times are clamped, labels are limited to 60 characters, and only Android sound addresses (`content://…`) are accepted.
- `allowBackup` is off, so alarms are not copied to anyone's cloud.

## Build

```sh
pip install fonttools
curl -L -o /tmp/doto.ttf "https://raw.githubusercontent.com/google/fonts/main/ofl/doto/Doto%5BROND,wght%5D.ttf"
python assets/make-font.py /tmp/doto.ttf assets/doto.ttf

cargo test --workspace --features omniclock-app/shots
cargo run -p omniclock-app --features shots --bin omniclock-shots -- shots   # pictures of every screen
```

The APK is built by `.github/workflows/rust.yml`: `cargo ndk` builds `libomniclock.so` for arm64, then Gradle packs it with the Java shell and signs it with the OmniClock key.

## Credits

Based on [Clock](https://github.com/BlackyHawky/Clock) by BlackyHawky (GPL-3.0). UI made with [Slint](https://slint.dev) (GPL-3.0). Doto font by Óliver Lalan (SIL Open Font License 1.1).
