//! Android entry point. `MainActivity` (a NativeActivity) starts this; the Java side
//! already opened the saved state in device-protected storage, so alarms also
//! work right after a reboot, before the phone is unlocked.
//!
//! The screens are drawn by Slint's software renderer straight into the activity's
//! window. That keeps the app small: no GPU renderer is shipped. This file is the small
//! platform layer around it: window size and density, touch, the Back key, and the
//! event loop with Slint's timers.

use std::ffi::c_void;
use std::ptr::null_mut;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use android_activity::input::{InputEvent, KeyAction, Keycode, MotionAction, Pointer};
use android_activity::ndk::hardware_buffer_format::HardwareBufferFormat;
use android_activity::ndk::native_window::NativeWindow;
use android_activity::{AndroidApp, InputStatus, MainEvent, PollEvent};
use jni_sys::{jobject, jvalue, JNIEnv, JavaVM, JNI_OK, JNI_VERSION_1_6};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, Rgb565Pixel,
};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize, PlatformError};

use crate::bridge::new_string;
use crate::Host;

struct AndroidHost {
    app: AndroidApp,
}

impl AndroidHost {
    /// Call `MainActivity.fromRust(String, String)`.
    fn call_java(&self, method: &str, args: &str) {
        unsafe {
            let vm = self.app.vm_as_ptr() as *mut JavaVM;
            let activity = self.app.activity_as_ptr() as jobject;
            if vm.is_null() || activity.is_null() {
                return;
            }
            let mut env: *mut c_void = null_mut();
            if ((**vm).v1_2.GetEnv)(vm, &mut env, JNI_VERSION_1_6) != JNI_OK {
                if ((**vm).v1_1.AttachCurrentThread)(vm, &mut env, null_mut()) != JNI_OK {
                    return;
                }
            }
            let env = env as *mut JNIEnv;
            let cls = ((**env).v1_1.GetObjectClass)(env, activity);
            let mid = ((**env).v1_1.GetMethodID)(
                env,
                cls,
                c"fromRust".as_ptr(),
                c"(Ljava/lang/String;Ljava/lang/String;)V".as_ptr(),
            );
            if mid.is_null() {
                ((**env).v1_1.ExceptionClear)(env);
                ((**env).v1_1.DeleteLocalRef)(env, cls);
                return;
            }
            let a = new_string(env, method);
            let b = new_string(env, args);
            let params = [jvalue { l: a }, jvalue { l: b }];
            ((**env).v1_1.CallVoidMethodA)(env, activity, mid, params.as_ptr());
            if ((**env).v1_2.ExceptionCheck)(env) {
                ((**env).v1_1.ExceptionDescribe)(env);
                ((**env).v1_1.ExceptionClear)(env);
            }
            ((**env).v1_1.DeleteLocalRef)(env, a);
            ((**env).v1_1.DeleteLocalRef)(env, b);
            ((**env).v1_1.DeleteLocalRef)(env, cls);
        }
    }
}

impl Host for AndroidHost {
    fn reschedule(&self) {
        self.call_java("reschedule", "{}");
    }
    fn pick_sound(&self, current: Option<&str>) {
        self.call_java(
            "pick_sound",
            &serde_json::json!({ "uri": current }).to_string(),
        );
    }
    fn open_url(&self, url: &str) {
        if url.starts_with("https://") {
            self.call_java("open_url", &serde_json::json!({ "url": url }).to_string());
        }
    }
    fn stop_ringing(&self) {
        self.call_java("stop_ringing", "{}");
    }
    fn exit(&self) {
        self.call_java("exit", "{}");
    }
    fn theme(&self, dark: bool) {
        self.call_java("theme", &serde_json::json!({ "dark": dark }).to_string());
    }
    fn edit_text(&self, key: &str, title: &str, text: &str, max: usize, live: bool) {
        let args = serde_json::json!({
            "key": key, "title": title, "text": text, "max": max, "live": live,
        });
        self.call_java("edit_text", &args.to_string());
    }
}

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
                MotionAction::Cancel => {
                    if touch.id.take().is_some() {
                        w.dispatch_event(WindowEvent::PointerExited);
                    }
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
    let host = Rc::new(AndroidHost { app: app.clone() });
    let Ok(ui) = crate::start(host.clone()) else {
        return;
    };
    let _ = ui.show();
    host.call_java("ready", "{}");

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
