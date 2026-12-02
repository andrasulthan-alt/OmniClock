//! Render each screen to a PNG without a display, to check the design.
//! Usage: omniclock-shots <out-dir> [dark|light]

use std::rc::Rc;

use app::{AppWindow, Look};
use omniclock as app;
use omniclock_core::{api, Alarm, State};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::Rgb8Pixel;
use slint::{ComponentHandle, PhysicalSize};

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

const W: u32 = 1080;
const H: u32 = 2340;
const SCALE: f32 = 2.75;

fn save(window: &MinimalSoftwareWindow, path: &std::path::Path) {
    for _ in 0..20 {
        slint::platform::update_timers_and_animations();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    window.request_redraw();
    let mut buf = vec![Rgb8Pixel::default(); (W * H) as usize];
    window.draw_if_needed(|r| {
        r.render(&mut buf, W as usize);
    });
    let f = std::fs::File::create(path).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), W, H);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().expect("png header");
    let bytes: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    w.write_image_data(&bytes).expect("png data");
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = std::path::PathBuf::from(args.next().unwrap_or_else(|| "shots".into()));
    let light = args.next().as_deref() == Some("light");
    std::fs::create_dir_all(&out).expect("out dir");

    let mut st = State::default();
    for (h, m, days, label, on) in [
        (6, 30, 0x1f, "Wake up", true),
        (7, 15, 0x60, "Gym", false),
        (22, 0, 0x7f, "Sleep", true),
    ] {
        st.save_alarm(Alarm {
            hour: h,
            minute: m,
            days,
            label: label.into(),
            enabled: on,
            ..Default::default()
        });
    }
    for c in ["Europe/London", "Asia/Tokyo", "America/New_York"] {
        st.add_city(c);
    }
    let now = chrono::Local::now().timestamp_millis();
    st.stopwatch.start(now - 84_370);
    st.stopwatch.laps = vec![40_200, 83_370 - 30_000];
    api::init_memory(st);

    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window.clone()))).expect("platform");
    window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
        scale_factor: SCALE,
    });
    window.set_size(PhysicalSize::new(W, H));

    let ui: AppWindow = app::start(Rc::new(app::NoHost)).expect("ui");
    ui.global::<Look>().set_dark(!light);
    ui.show().expect("show");
    let tag = if light { "light" } else { "dark" };

    ui.set_tab(0);
    save(&window, &out.join(format!("alarm-{tag}.png")));
    ui.set_tab(1);
    save(&window, &out.join(format!("clock-{tag}.png")));
    ui.set_tab(2);
    ui.invoke_timer_key("5".into());
    ui.invoke_timer_key("00".into());
    save(&window, &out.join(format!("timer-{tag}.png")));
    ui.invoke_timer_start();
    save(&window, &out.join(format!("timer-run-{tag}.png")));
    ui.set_tab(3);
    save(&window, &out.join(format!("stopwatch-{tag}.png")));
    ui.invoke_alarm_open(1);
    save(&window, &out.join(format!("editor-{tag}.png")));
    ui.set_editor_open(false);
    ui.invoke_picker_search("to".into());
    ui.set_picker_open(true);
    save(&window, &out.join(format!("picker-{tag}.png")));
    ui.set_picker_open(false);
    ui.set_settings_open(true);
    save(&window, &out.join(format!("settings-{tag}.png")));
    ui.set_settings_open(false);
    ui.set_ring_label("Wake up".into());
    ui.set_ring_open(true);
    save(&window, &out.join(format!("ring-{tag}.png")));
}
