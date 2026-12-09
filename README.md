<p align="center">
  <img src="docs/icon.png" width="120" alt="OmniClock icon" />
</p>

<h1 align="center">OmniClock</h1>

<p align="center">
  A Nothing-style clock for Android: alarm, world clock, timer and stopwatch.<br/>
  Dot-matrix digits, one red accent. No internet, no ads, written in Rust.
</p>

<p align="center">
  <a href="https://apps.obtainium.imranr.dev/redirect?r=obtainium://app/%7B%22id%22%3A%22app.omniclock%22%2C%22url%22%3A%22https%3A%2F%2Fgithub.com%2Fandrasulthan-alt%2FOmniClock%22%2C%22author%22%3A%22andrasulthan-alt%22%2C%22name%22%3A%22OmniClock%22%7D"><img src="docs/obtainium.png" height="48" alt="Get it on Obtainium" /></a>
</p>

---

> **New in 2.3.0: the Android side is Rust too.** Alarms, the ringing sound, notifications and the widgets now run in Rust, not only the screens. What is left in Java are a few entry points of a few lines each, because Android only starts apps through Java classes. The old 1.x code is gone from this repository. Coming from 1.x? Your alarms move over; add the home-screen widgets again after updating.

<p align="center">
  <img src="docs/screenshots/alarm.png" width="19%" alt="Alarms" />
  <img src="docs/screenshots/clock.png" width="19%" alt="Clock and world clock" />
  <img src="docs/screenshots/timer.png" width="19%" alt="Timer" />
  <img src="docs/screenshots/stopwatch.png" width="19%" alt="Stopwatch" />
  <img src="docs/screenshots/widgets.png" width="19%" alt="Dot-matrix home-screen widgets" />
</p>
<p align="center"><sub>Alarm · Clock · Timer · Stopwatch · Widgets (previews drawn from the app's colors, font and layout)</sub></p>

## What it does

OmniClock is an alarm, clock, timer and stopwatch app with home-screen widgets that look like they belong on a Nothing phone, even on phones from other brands.

## Features

- **Nothing look** — pure black (or white) with neutral gray cards, one red accent, dot-matrix screen titles
- **Dot-matrix widgets** — digital and vertical clock widgets with dot-matrix digits and red minutes, drawn as an image so they also work on launchers that ignore app fonts (like Huawei)
- **Dot-matrix analog widget** — a ring of dots with red hands
- **Everything a clock needs** — alarms with repeat days, snooze and "skip next ring", world clock, timer and stopwatch
- **Made to ring** — on time in battery saver, after a reboot (even before you unlock the phone), and still when the phone delivers the alarm a few minutes late
- **Written in Rust** — alarms, every screen, the ringing sound, notifications and widgets; Java only for the entry points Android requires
- **Small** — about 4 MB, English only

## Privacy

- **No internet permission** — OmniClock cannot send anything anywhere
- No ads, no analytics, no trackers
- The only permissions are the ones an alarm clock needs: notifications, vibration, exact alarms, waking the phone and showing the ringing screen over the lock screen, and restoring alarms after a reboot
- Alarms are not copied to any cloud backup

## Install

1. **Komi Store:** https://github-store.org/app?repo=andrasulthan-alt/OmniClock
2. **Obtainium:** add `https://github.com/andrasulthan-alt/OmniClock`
3. **Manual:** download the APK from [Releases](https://github.com/andrasulthan-alt/OmniClock/releases)

Every release is signed with the same key, so updates install over the previous version. Each APK comes with a `.sha256` file so you can check the download.

OmniClock 2 needs Android 8 or newer on a 64-bit phone, and is made for Android 12 and newer. On Android 14 and newer it asks once to allow full-screen alerts; allow it, so the ringing screen can show over the lock screen.

### Adding a widget

Long-press an empty spot on the home screen → **Widgets** → **OmniClock** → drag **Digital clock**, **Vertical clock** or **Analogue clock** to the home screen.

If you updated from 1.x, your old widgets stop updating. Remove them and add them again.

### Huawei and other phones with strict battery saving

The dot-matrix widgets refresh once a minute, and alarms must be able to ring on time. Allow OmniClock to run in the background (on Huawei: **Settings → Battery → App launch → OmniClock → Manage manually**, then turn on all three switches).

## OmniClock 2 and 1.x

Since 2.0, OmniClock is written in Rust. The code is in the [`rust`](rust) folder, and the [OmniClock 2 README](rust/README.md) explains how it is built. The Java app of 1.x is no longer in this repository; its code is still there under the [v1.0.1 tag](https://github.com/andrasulthan-alt/OmniClock/tree/v1.0.1).

A few 1.x extras are not in 2.0 yet: the screensaver, several timers at once, and transparent widgets. If you need them, [1.0.1](https://github.com/andrasulthan-alt/OmniClock/releases/tag/v1.0.1) is still on the Releases page. To go back from 2.0 you have to uninstall it first, because Android does not install an older version over a newer one.

## Credits

OmniClock is based on [Clock by BlackyHawky](https://github.com/BlackyHawky/Clock), which itself is based on the AOSP DeskClock. Many thanks to BlackyHawky and all contributors of the original app.

The dot-matrix font is [Doto](https://github.com/oliverlalan/Doto) and the text font is [Inter](https://github.com/rsms/inter) (both SIL Open Font License 1.1). The screens of OmniClock 2 are made with [Slint](https://slint.dev) (GPL-3.0).

## License

OmniClock is licensed under the [GNU General Public License v3.0](LICENSE). OmniClock 1.x contains parts from AOSP, which are licensed under the [Apache License 2.0](LICENSE-Apache-2.0).
