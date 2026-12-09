//! The screens' thread on Android. `MainActivity` (a NativeActivity) starts this after
//! `droid` opened the saved state in device-protected storage, so alarms also work
//! right after a reboot, before the phone is unlocked.
//!
//! The screens are drawn by Slint's software renderer straight into the activity's
//! window. That keeps the app small: no GPU renderer is shipped. This file is the small
//! platform layer around it: window size and density, touch, the Back key, and the
//! event loop with Slint's timers.

use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use android_activity::input::{InputEvent, KeyAction, Keycode, MotionAction, Pointer};
use android_activity::ndk::hardware_buffer_format::HardwareBufferFormat;
use android_activity::ndk::native_window::NativeWindow;
use android_activity::{AndroidApp, InputStatus, MainEvent, PollEvent};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, Rgb565Pixel,
};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize, PlatformError};

use crate::droid::JavaHost;

struct AndroidPlatform {
    window: Rc<MinimalSoftwareWindow>,
    start: Instant,
}

impl Platform for AndroidPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }
    fn duration_since_start(&self) -> Duration {
        self.start.elapsed()
    }
}

/// The finger that is being followed; a second finger is ignored.
struct Touch {
    id: Option<i32>,
}

fn at(p: &Pointer<'_>, scale: f32) -> LogicalPosition {
    LogicalPosition::new(p.x() / scale, p.y() / scale)
}

fn on_input(
    event: &InputEvent,
    window: &MinimalSoftwareWindow,
    scale: f32,
    touch: &mut Touch,
) -> InputStatus {
    let w = window.window();
    match event {
        InputEvent::MotionEvent(m) => {
            let index = m.pointer_index();
            let p = m.pointer_at_index(index);
            match m.action() {
                MotionAction::Down => {
                    touch.id = Some(p.pointer_id());
                    w.dispatch_event(WindowEvent::PointerPressed {
                        position: at(&p, scale),
                        button: PointerEventButton::Left,
                    });
                }
                MotionAction::Move => {
                    if let Some(id) = touch.id {
                        if let Some(q) = m.pointers().find(|q| q.pointer_id() == id) {
                            w.dispatch_event(WindowEvent::PointerMoved {
                                position: at(&q, scale),
                            });
                        }
                    }
                }
                MotionAction::Up | MotionAction::PointerUp => {
                    if touch.id == Some(p.pointer_id()) {
                        touch.id = None;
                        w.dispatch_event(WindowEvent::PointerReleased {
                            position: at(&p, scale),
                            button: PointerEventButton::Left,
                        });
                        w.dispatch_event(WindowEvent::PointerExited);
                    }
                }
                // The gesture was taken over (for example by the system): let go.
                MotionAction::Cancel if touch.id.take().is_some() => {
                    w.dispatch_event(WindowEvent::PointerExited);
                }
                _ => {}
            }
            InputStatus::Handled
        }
        // Android 12: Back arrives as a key. (13 and newer: MainActivity's callback.)
        InputEvent::KeyEvent(k) if k.key_code() == Keycode::Back => {
            if k.action() == KeyAction::Up {
                crate::BACK.store(true, Ordering::Relaxed);
            }
            InputStatus::Handled
        }
        _ => InputStatus::Unhandled,
    }
}

/// Draw the screen into the window if anything changed.
fn draw(window: &MinimalSoftwareWindow, native: &NativeWindow) {
    window.draw_if_needed(|renderer| {
        let Ok(mut buffer) = native.lock(None) else {
            return;
        };
        let (width, height, stride) = (buffer.width(), buffer.height(), buffer.stride());
        let size = window.window().size();
        if width < size.width as usize || height < size.height as usize {
            // The window is changing size; the next frame has the new size.
            window.request_redraw();
            return;
        }
        let pixels = stride * height;
        match buffer.format() {
            HardwareBufferFormat::R8G8B8A8_UNORM | HardwareBufferFormat::R8G8B8X8_UNORM => {
                // SAFETY: the locked buffer holds stride × height pixels of 4 bytes, laid
                // out as R, G, B, A, the same as PremultipliedRgbaColor (repr(C)).
                let px = unsafe {
                    std::slice::from_raw_parts_mut(
                        buffer.bits() as *mut PremultipliedRgbaColor,
                        pixels,
                    )
                };
                renderer.render(px, stride);
            }
            HardwareBufferFormat::R5G6B5_UNORM => {
                // SAFETY: stride × height pixels of 2 bytes, the layout of Rgb565Pixel.
                let px = unsafe {
                    std::slice::from_raw_parts_mut(buffer.bits() as *mut Rgb565Pixel, pixels)
                };
                renderer.render(px, stride);
            }
            _ => {}
        }
    });
}

/// Match Slint's window to the Android window: pixel density and size.
fn fit(window: &MinimalSoftwareWindow, native: &NativeWindow, app: &AndroidApp, scale: &mut f32) {
    let density = app.config().density().unwrap_or(160).max(80) as f32;
    let s = density / 160.0;
    if s != *scale {
        *scale = s;
        window
            .window()
            .dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: s });
        crate::ENV_CHANGED.store(true, Ordering::Relaxed);
    }
    let size = PhysicalSize::new(native.width().max(1) as u32, native.height().max(1) as u32);
    window.window().set_size(size);
    window.request_redraw();
}

#[no_mangle]
fn android_main(app: AndroidApp) {
    if let Some(dir) = app.internal_data_path() {
        // Only used if the Java side did not open the state first.
        omniclock_core::api::init(dir);
    }
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let platform = AndroidPlatform {
        window: window.clone(),
        start: Instant::now(),
    };
    if slint::platform::set_platform(Box::new(platform)).is_err() {
        return;
    }
    let Ok(ui) = crate::start(Rc::new(JavaHost)) else {
        return;
    };
    let _ = ui.show();

    let mut native: Option<NativeWindow> = None;
    let mut scale = 0.0f32;
    let mut touch = Touch { id: None };
    let mut quit = false;
    while !quit {
        let wait = if window.has_active_animations() {
            Duration::ZERO
        } else {
            slint::platform::duration_until_next_timer_update()
                .unwrap_or(Duration::from_millis(500))
                .min(Duration::from_millis(500))
        };
        app.poll_events(Some(wait), |event| {
            if let PollEvent::Main(main) = event {
                match main {
                    MainEvent::InitWindow { .. } => {
                        native = app.native_window();
                        if let Some(nw) = &native {
                            // Default is often 16-bit colour; ask for 8 bits per channel.
                            let _ = nw.set_buffers_geometry(
                                0,
                                0,
                                Some(HardwareBufferFormat::R8G8B8X8_UNORM),
                            );
                            fit(&window, nw, &app, &mut scale);
                        }
                    }
                    MainEvent::TerminateWindow { .. } => native = None,
                    MainEvent::WindowResized { .. }
                    | MainEvent::ContentRectChanged { .. }
                    | MainEvent::ConfigChanged { .. } => {
                        if let Some(nw) = &native {
                            fit(&window, nw, &app, &mut scale);
                        }
                    }
                    // Android waits for this frame (for example while rotating): draw now.
                    MainEvent::RedrawNeeded { .. } => {
                        if let Some(nw) = &native {
                            window.request_redraw();
                            draw(&window, nw);
                        }
                    }
                    MainEvent::Destroy => quit = true,
                    _ => {}
                }
            }
        });
        if let Ok(mut events) = app.input_events_iter() {
            while events.next(|e| on_input(e, &window, scale.max(0.5), &mut touch)) {}
        }
        // Timers (the clock tick) and animations, then draw what changed right away.
        slint::platform::update_timers_and_animations();
        if let Some(nw) = &native {
            draw(&window, nw);
        }
    }
    drop(ui);
}
