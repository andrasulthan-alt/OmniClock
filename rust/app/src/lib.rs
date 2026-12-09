//! OmniClock app: the Slint screens and how they talk to the core and to Android.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use chrono::{Datelike, Local, Timelike, Utc};
use omniclock_core::{self as occ, api, timer, world, Alarm, Theme};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

#[macro_use]
mod jcall;
#[cfg(target_os = "android")]
mod android;
pub mod bridge;
pub mod droid;

slint::include_modules!();

/// What the platform does for the UI. On Android this is `droid::JavaHost`.
pub trait Host {
    /// Tell Android's alarm scheduler about the next thing that rings.
    fn reschedule(&self);
    /// Open the system sound picker (with the current sound selected).
    fn pick_sound(&self, current: Option<&str>);
    fn open_url(&self, url: &str);
    /// Stop the alarm sound and vibration.
    fn stop_ringing(&self);
    /// The app switched between dark and light (for the status bar icons).
    fn theme(&self, dark: bool);
    /// Back was pressed with nothing left to close: leave the app.
    fn exit(&self);
    /// Ask for a line of text in Android's own text box (it handles every keyboard and
    /// language). The answer comes back through `bridge` as `text`. `live` sends every
    /// change, for search as you type.
    fn edit_text(&self, key: &str, title: &str, text: &str, max: usize, live: bool);
}

pub struct NoHost;
impl Host for NoHost {
    fn reschedule(&self) {}
    fn pick_sound(&self, _: Option<&str>) {}
    fn open_url(&self, _: &str) {}
    fn stop_ringing(&self) {}
    fn theme(&self, _: bool) {}
    fn exit(&self) {}
    fn edit_text(&self, _: &str, _: &str, _: &str, _: usize, _: bool) {}
}

// Things the Android side tells the UI. They are picked up on the next UI tick.
pub(crate) static IS24: AtomicBool = AtomicBool::new(true);
pub(crate) static NIGHT: AtomicBool = AtomicBool::new(true);
pub(crate) static ENV_CHANGED: AtomicBool = AtomicBool::new(true);
/// Back was pressed (key or Android 13+ callback); it is handled on the next tick.
pub(crate) static BACK: AtomicBool = AtomicBool::new(false);
/// Room taken by the status bar and the navigation bar, in screen pixels.
pub(crate) static INSET_TOP: AtomicU32 = AtomicU32::new(0);
pub(crate) static INSET_BOTTOM: AtomicU32 = AtomicU32::new(0);
/// Text typed in Android's text box: (which field, text).
pub(crate) static TEXT_IN: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

#[derive(Clone, Debug, Default)]
pub(crate) struct RingRequest {
    pub kind: String,
    pub id: u32,
    pub label: String,
}

pub(crate) static RING_REQUEST: Mutex<Option<RingRequest>> = Mutex::new(None);
pub(crate) static RING_CLOSE: AtomicBool = AtomicBool::new(false);
pub(crate) static SOUND_PICKED: Mutex<Option<(String, String)>> = Mutex::new(None);

#[derive(Default)]
struct UiState {
    entry: String,
    generation: u64,
    last_minute: Option<(u32, u32, u32)>,
    ringtone: Option<String>,
    sound_name: String,
    ring: Option<RingRequest>,
    toast_until: i64,
}

fn now_ms() -> i64 {
    Local::now().timestamp_millis()
}

fn hm(hour: u32, minute: u32) -> (String, String) {
    let is24 = IS24.load(Ordering::Relaxed);
    let t = occ::format_hm(hour, minute, is24);
    (
        t,
        if is24 {
            String::new()
        } else {
            occ::am_pm(hour).to_string()
        },
    )
}

fn date_text(d: &chrono::DateTime<Local>) -> String {
    const DAYS: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    format!(
        "{}, {} {}",
        DAYS[d.weekday().num_days_from_monday() as usize],
        MONTHS[d.month0() as usize],
        d.day()
    )
}

fn entry_ms(entry: &str) -> i64 {
    let digits = format!("{entry:0>6}");
    let n = |s: &str| s.parse::<i64>().unwrap_or(0);
    (n(&digits[0..2]) * 3600 + n(&digits[2..4]) * 60 + n(&digits[4..6])) * 1000
}

fn entry_text(entry: &str) -> String {
    let d = format!("{entry:0>6}");
    format!("{}h {}m {}s", &d[0..2], &d[2..4], &d[4..6])
}

fn city_rows(ids: &[String]) -> Vec<CityRow> {
    let now = Utc::now();
    ids.iter()
        .filter_map(|id| {
            let c = world::city(id)?;
            let (h, m) = world::time_in(id, now)?;
            let (time, ampm) = hm(h, m);
            Some(CityRow {
                id: id.into(),
                name: c.name.into(),
                sub: world::relative_text(id, now, &Local)
                    .unwrap_or_default()
                    .into(),
                time: time.into(),
                ampm: ampm.into(),
            })
        })
        .collect()
}

/// Build the window, wire every button and start the clock tick.
pub fn start(host: Rc<dyn Host>) -> Result<AppWindow, slint::PlatformError> {
    let ui = AppWindow::new()?;
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    let state = Rc::new(RefCell::new(UiState::default()));

    let changed = {
        let host = host.clone();
        move || host.reschedule()
    };

    // ── Alarms ──
    {
        let ui_w = ui.as_weak();
        let changed = changed.clone();
        let state = state.clone();
        ui.on_alarm_toggled(move |id, on| {
            let now = Local::now();
            let next = api::with(|st| {
                let a = st.alarm_mut(id as u32)?;
                a.enabled = on;
                a.snoozed_until = None;
                a.skip_until = None;
                if on {
                    a.next_trigger(&now)
                } else {
                    None
                }
            });
            changed();
            if let (Some(ui), Some(at)) = (ui_w.upgrade(), next) {
                toast(
                    &ui,
                    &state,
                    &occ::alarm::time_until_text(now.timestamp_millis(), at),
                );
            }
        });
    }
    {
        let ui_w = ui.as_weak();
        let state = state.clone();
        ui.on_alarm_open(move |id| {
            let Some(ui) = ui_w.upgrade() else { return };
            let a = api::read(|st| st.alarm(id as u32).cloned()).unwrap_or_else(|| {
                let next = Local::now() + chrono::Duration::hours(1);
                Alarm {
                    id: 0,
                    hour: next.hour() as u8,
                    minute: 0,
                    vibrate: true,
                    ..Default::default()
                }
            });
            ui.set_edit_id(a.id as i32);
            ui.set_edit_hour(a.hour as i32);
            ui.set_edit_minute(a.minute as i32);
            ui.set_edit_days(a.days as i32);
            ui.set_edit_label(a.label.clone().into());
            ui.set_edit_vibrate(a.vibrate);
            {
                let mut s = state.borrow_mut();
                s.ringtone = a.ringtone.clone();
                s.sound_name = a.sound_name.clone();
                ui.set_edit_sound(sound_text(&s.ringtone, &s.sound_name).into());
            }
            ui.set_edit_skipping(a.is_skipping(&Local::now()));
            update_preview(&ui);
            ui.set_editor_open(true);
        });
    }
    {
        let ui_w = ui.as_weak();
        ui.on_edit_changed(move || {
            if let Some(ui) = ui_w.upgrade() {
                update_preview(&ui);
            }
        });
    }
    {
        let ui_w = ui.as_weak();
        let state = state.clone();
        let changed = changed.clone();
        ui.on_edit_save(move || {
            let Some(ui) = ui_w.upgrade() else { return };
            let a = edited_alarm(&ui, &state.borrow());
            let now = Local::now();
            let next = a.next_trigger(&now);
            let id = api::with(|st| st.save_alarm(a));
            changed();
            ui.set_editor_open(false);
            if id == 0 {
                toast(&ui, &state, "You can have up to 100 alarms.");
            } else if let Some(at) = next {
                toast(
                    &ui,
                    &state,
                    &occ::alarm::time_until_text(now.timestamp_millis(), at),
                );
            }
        });
    }
    {
        let ui_w = ui.as_weak();
        let changed = changed.clone();
        let state = state.clone();
        ui.on_edit_delete(move || {
            let Some(ui) = ui_w.upgrade() else { return };
            let id = ui.get_edit_id() as u32;
            api::with(|st| st.delete_alarm(id));
            changed();
            ui.set_editor_open(false);
            toast(&ui, &state, "Alarm deleted");
        });
    }
    {
        let ui_w = ui.as_weak();
        let changed = changed.clone();
        let state = state.clone();
        ui.on_edit_skip(move || {
            let Some(ui) = ui_w.upgrade() else { return };
            let id = ui.get_edit_id() as u32;
            let now = Local::now();
            let skipping = api::with(|st| {
                let a = st.alarm_mut(id)?;
                if a.is_skipping(&now) {
                    a.skip_until = None;
                } else {
                    a.enabled = true;
                    a.skip_next(&now);
                }
                Some(a.is_skipping(&now))
            });
            changed();
            if let Some(sk) = skipping {
                ui.set_edit_skipping(sk);
                toast(
                    &ui,
                    &state,
                    if sk {
                        "The next ring is skipped"
                    } else {
                        "It will ring next time"
                    },
                );
            }
        });
    }
    {
        let host = host.clone();
        let state = state.clone();
        ui.on_edit_pick_sound(move || {
            let cur = state.borrow().ringtone.clone();
            host.pick_sound(cur.as_deref());
        });
    }

    // ── Text fields: typed in Android's own text box ──
    {
        let host = host.clone();
        ui.on_edit_text(move |key, text| match key.as_str() {
            "label" => host.edit_text("label", "Alarm label", &text, occ::store::MAX_LABEL, false),
            "city" => host.edit_text("city", "Search cities", &text, 40, true),
            _ => {}
        });
    }

    // ── World clock ──
    {
        let ui_w = ui.as_weak();
        ui.on_picker_search(move |q| {
            let Some(ui) = ui_w.upgrade() else { return };
            let ids: Vec<String> = world::search(&q, 120).into_iter().map(|c| c.id).collect();
            let mut rows = city_rows(&ids);
            for r in &mut rows {
                if let Some(c) = world::city(&r.id) {
                    r.sub = c.region.into();
                }
            }
            ui.set_picker_results(ModelRc::new(VecModel::from(rows)));
        });
    }
    {
        let ui_w = ui.as_weak();
        let state = state.clone();
        ui.on_city_add(move |id| {
            let added = api::with(|st| st.add_city(&id));
            if let Some(ui) = ui_w.upgrade() {
                if !added {
                    toast(&ui, &state, "That city is already on your list.");
                }
            }
        });
    }
    ui.on_city_remove(move |id| api::with(|st| st.remove_city(&id)));

    // ── Timer ──
    {
        let ui_w = ui.as_weak();
        let state = state.clone();
        ui.on_timer_key(move |k| {
            let Some(ui) = ui_w.upgrade() else { return };
            let mut s = state.borrow_mut();
            match k.as_str() {
                "del" => {
                    s.entry.pop();
                }
                k => {
                    for c in k.chars() {
                        if s.entry.len() < 6 && !(s.entry.is_empty() && c == '0') {
                            s.entry.push(c);
                        }
                    }
                }
            }
            ui.set_timer_entry(entry_text(&s.entry).into());
            ui.set_timer_entry_empty(s.entry.is_empty());
        });
    }
    {
        let state = state.clone();
        let changed = changed.clone();
        ui.on_timer_start(move || {
            let ms = entry_ms(&state.borrow().entry);
            if ms > 0 {
                api::with(|st| st.timer.start(ms, now_ms()));
                state.borrow_mut().entry.clear();
                changed();
            }
        });
    }
    {
        let changed = changed.clone();
        ui.on_timer_pause(move || {
            api::with(|st| st.timer.pause(now_ms()));
            changed();
        });
    }
    {
        let changed = changed.clone();
        ui.on_timer_resume(move || {
            api::with(|st| st.timer.resume(now_ms()));
            changed();
        });
    }
    {
        let changed = changed.clone();
        let ui_w = ui.as_weak();
        let state = state.clone();
        ui.on_timer_reset(move || {
            api::with(|st| st.timer.reset());
            changed();
            state.borrow_mut().entry.clear();
            if let Some(ui) = ui_w.upgrade() {
                ui.set_timer_entry(entry_text("").into());
                ui.set_timer_entry_empty(true);
            }
        });
    }
    {
        let changed = changed.clone();
        ui.on_timer_plus(move || {
            api::with(|st| st.timer.add_minute(now_ms()));
            changed();
        });
    }

    // ── Stopwatch ──
    ui.on_sw_start(|| api::with(|st| st.stopwatch.start(now_ms())));
    ui.on_sw_pause(|| api::with(|st| st.stopwatch.pause(now_ms())));
    ui.on_sw_reset(|| api::with(|st| st.stopwatch.reset()));
    ui.on_sw_lap(|| api::with(|st| st.stopwatch.lap(now_ms())));

    // ── Settings ──
    {
        let host = host.clone();
        ui.on_set_theme_to(move |t| {
            let theme = match t {
                1 => Theme::Dark,
                2 => Theme::Light,
                _ => Theme::System,
            };
            api::with(|st| st.settings.theme = theme);
            host.theme(is_dark(theme));
            ENV_CHANGED.store(true, Ordering::Relaxed);
        });
    }
    ui.on_set_snooze_to(|m| api::with(|st| st.settings.snooze_minutes = m as u32));
    {
        let host = host.clone();
        ui.on_open_url(move |u| host.open_url(&u));
    }

    // ── Ringing ──
    {
        let ui_w = ui.as_weak();
        let state = state.clone();
        let host = host.clone();
        ui.on_ring_dismiss(move || {
            let r = state.borrow_mut().ring.take();
            if let Some(r) = r {
                api::call(
                    "dismiss",
                    &serde_json::json!({ "kind": r.kind, "id": r.id }).to_string(),
                );
            }
            host.stop_ringing();
            host.reschedule();
            if let Some(ui) = ui_w.upgrade() {
                ui.set_ring_open(false);
            }
        });
    }
    {
        let ui_w = ui.as_weak();
        let state = state.clone();
        let host = host.clone();
        ui.on_ring_snooze(move || {
            let r = state.borrow_mut().ring.take();
            let Some(r) = r else { return };
            api::call(
                "snooze",
                &serde_json::json!({ "kind": r.kind, "id": r.id }).to_string(),
            );
            host.stop_ringing();
            host.reschedule();
            if let Some(ui) = ui_w.upgrade() {
                ui.set_ring_open(false);
                if r.kind == "alarm" {
                    let m = api::read(|st| st.settings.snooze_minutes);
                    toast(&ui, &state, &format!("Snoozed for {m} min"));
                } else {
                    ui.set_tab(2);
                }
            }
        });
    }

    ui.set_timer_entry(entry_text("").into());
    refresh(&ui, &state, true);
    let tick = slint::Timer::default();
    {
        let ui_w = ui.as_weak();
        let state = state.clone();
        let host = host.clone();
        tick.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(100),
            move || {
                if let Some(ui) = ui_w.upgrade() {
                    // Back: close the top layer, or leave the app when there is none.
                    if BACK.swap(false, Ordering::Relaxed) && !ui.invoke_back() {
                        host.exit();
                    }
                    refresh(&ui, &state, false);
                }
            },
        );
    }
    // The tick lives as long as the app.
    std::mem::forget(tick);
    Ok(ui)
}

fn is_dark(theme: Theme) -> bool {
    match theme {
        Theme::Dark => true,
        Theme::Light => false,
        Theme::System => NIGHT.load(Ordering::Relaxed),
    }
}

fn sound_text(uri: &Option<String>, name: &str) -> String {
    match uri {
        None => "Default alarm sound".into(),
        Some(_) if !name.is_empty() => name.into(),
        Some(_) => "Custom sound".into(),
    }
}

fn edited_alarm(ui: &AppWindow, s: &UiState) -> Alarm {
    let id = ui.get_edit_id() as u32;
    let base = api::read(|st| st.alarm(id).cloned()).unwrap_or_default();
    Alarm {
        id,
        hour: ui.get_edit_hour().clamp(0, 23) as u8,
        minute: ui.get_edit_minute().clamp(0, 59) as u8,
        days: (ui.get_edit_days() & 0x7f) as u8,
        enabled: true,
        label: ui.get_edit_label().to_string(),
        vibrate: ui.get_edit_vibrate(),
        ringtone: s.ringtone.clone(),
        sound_name: s.sound_name.clone(),
        ..base
    }
}

fn update_preview(ui: &AppWindow) {
    let a = Alarm {
        hour: ui.get_edit_hour().clamp(0, 23) as u8,
        minute: ui.get_edit_minute().clamp(0, 59) as u8,
        days: (ui.get_edit_days() & 0x7f) as u8,
        ..Default::default()
    };
    let now = Local::now();
    let text = a
        .next_trigger(&now)
        .map(|at| occ::alarm::time_until_text(now.timestamp_millis(), at))
        .unwrap_or_default();
    ui.set_edit_preview(text.into());
}

fn toast(ui: &AppWindow, state: &Rc<RefCell<UiState>>, text: &str) {
    ui.set_toast(text.into());
    state.borrow_mut().toast_until = now_ms() + 2_600;
}

/// Bring the screen up to date. Cheap enough to run ten times a second.
fn refresh(ui: &AppWindow, state: &Rc<RefCell<UiState>>, force: bool) {
    let now = Local::now();
    let ms = now.timestamp_millis();
    let mut s = state.borrow_mut();

    // Messages from the Android side.
    let env_changed = ENV_CHANGED.swap(false, Ordering::Relaxed);
    if env_changed || force {
        let scale = ui.window().scale_factor().max(0.5);
        ui.set_inset_top(INSET_TOP.load(Ordering::Relaxed) as f32 / scale);
        ui.set_inset_bottom(INSET_BOTTOM.load(Ordering::Relaxed) as f32 / scale);
        let theme = api::read(|st| st.settings.theme);
        ui.set_is24(IS24.load(Ordering::Relaxed));
        ui.global::<Look>().set_dark(is_dark(theme));
        ui.set_set_theme(match theme {
            Theme::System => 0,
            Theme::Dark => 1,
            Theme::Light => 2,
        });
    }
    let typed: Vec<(String, String)> = TEXT_IN
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default();
    for (key, text) in typed {
        match key.as_str() {
            "label" => {
                let t: String = text.trim().chars().take(occ::store::MAX_LABEL).collect();
                ui.set_edit_label(t.into());
            }
            "city" => {
                let t: String = text.chars().take(40).collect();
                ui.set_picker_query(t.clone().into());
                ui.invoke_picker_search(t.into());
            }
            _ => {}
        }
    }
    if let Some(r) = RING_REQUEST.lock().ok().and_then(|mut g| g.take()) {
        ui.set_ring_kind(r.kind.clone().into());
        ui.set_ring_label(r.label.clone().into());
        ui.set_ring_open(true);
        s.ring = Some(r);
    }
    if RING_CLOSE.swap(false, Ordering::Relaxed) {
        s.ring = None;
        ui.set_ring_open(false);
    }
    if let Some((uri, name)) = SOUND_PICKED.lock().ok().and_then(|mut g| g.take()) {
        s.ringtone = if uri.is_empty() { None } else { Some(uri) };
        s.sound_name = name;
        ui.set_edit_sound(sound_text(&s.ringtone, &s.sound_name).into());
    }
    if s.toast_until != 0 && ms > s.toast_until {
        s.toast_until = 0;
        ui.set_toast(SharedString::new());
    }

    // Clock texts once a minute (or when something changed).
    let gen = api::generation();
    let minute_key = (now.hour(), now.minute(), now.day());
    let data_changed = gen != s.generation;
    if force || env_changed || data_changed || s.last_minute != Some(minute_key) {
        s.last_minute = Some(minute_key);
        s.generation = gen;
        let (t, ampm) = hm(now.hour(), now.minute());
        ui.set_now_time(t.into());
        ui.set_now_ampm(ampm.into());
        ui.set_now_date(date_text(&now).into());

        let (alarms, cities, next, settings) = api::read(|st| {
            (
                st.sorted_alarms(),
                st.cities.clone(),
                st.next_alarm(&now),
                st.settings.clone(),
            )
        });
        let next_text = next
            .and_then(|(id, at)| alarms.iter().find(|a| a.id == id).map(|a| (a, at)))
            .map(|(a, at)| {
                let (t, ampm) = hm(a.hour as u32, a.minute as u32);
                let when = occ::alarm::time_until_text(ms, at).replacen("Rings in", "in", 1);
                if ampm.is_empty() {
                    format!("Next alarm {t}, {when}")
                } else {
                    format!("Next alarm {t} {ampm}, {when}")
                }
            })
            .unwrap_or_default();
        ui.set_next_alarm(next_text.into());
        let rows: Vec<AlarmRow> = alarms
            .iter()
            .map(|a| {
                let (time, ampm) = hm(a.hour as u32, a.minute as u32);
                let note = if !a.enabled {
                    ""
                } else if a.snoozed_until.is_some_and(|x| x > ms) {
                    "Snoozed"
                } else if a.is_skipping(&now) {
                    "Skipping next"
                } else if next.is_some_and(|(id, _)| id == a.id) {
                    "Next"
                } else {
                    ""
                };
                AlarmRow {
                    id: a.id as i32,
                    time: time.into(),
                    ampm: ampm.into(),
                    label: a.label.clone().into(),
                    days: a.days_text().into(),
                    enabled: a.enabled,
                    note: note.into(),
                }
            })
            .collect();
        ui.set_alarms(ModelRc::new(VecModel::from(rows)));
        ui.set_cities(ModelRc::new(VecModel::from(city_rows(&cities))));
        ui.set_set_snooze(settings.snooze_minutes as i32);
    }

    // Timer and stopwatch every tick while they run.
    let (t, sw) = api::read(|st| (st.timer.clone(), st.stopwatch.clone()));
    let tstate = if t.finished {
        3
    } else if t.is_running() {
        1
    } else if t.is_set() && t.remaining_ms > 0 && t.remaining_ms < t.duration_ms {
        2
    } else {
        0
    };
    ui.set_timer_state(tstate);
    if tstate != 0 {
        ui.set_timer_text(timer::format_countdown(t.remaining(ms)).into());
        ui.set_timer_progress(t.progress(ms));
    } else if t.is_set() && s.entry.is_empty() && (data_changed || force) {
        // A stopped timer offers its last length again.
        let secs = t.duration_ms / 1000;
        s.entry = format!("{:02}{:02}{:02}", secs / 3600, (secs / 60) % 60, secs % 60)
            .trim_start_matches('0')
            .to_string();
        ui.set_timer_entry(entry_text(&s.entry).into());
        ui.set_timer_entry_empty(s.entry.is_empty());
    }
    let elapsed = sw.elapsed(ms);
    let (main, hund) = timer::format_stopwatch(elapsed);
    ui.set_sw_main(main.into());
    ui.set_sw_hund(hund.into());
    ui.set_sw_running(sw.is_running());
    ui.set_sw_started(elapsed > 0);
    ui.set_sw_progress((elapsed % 60_000) as f32 / 60_000.0);
    if data_changed || force {
        let laps: Vec<LapRow> = sw
            .lap_rows()
            .into_iter()
            .map(|(n, lap, total)| LapRow {
                num: n.to_string().into(),
                lap: timer::format_lap(lap).into(),
                total: timer::format_lap(total).into(),
            })
            .collect();
        ui.set_laps(ModelRc::new(VecModel::from(laps)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_entry() {
        assert_eq!(entry_text(""), "00h 00m 00s");
        assert_eq!(entry_text("500"), "00h 05m 00s");
        assert_eq!(entry_ms("500"), 300_000);
        assert_eq!(entry_ms("13000"), 3_600_000 + 30 * 60_000);
        assert_eq!(entry_ms("90"), 90_000);
    }
}
