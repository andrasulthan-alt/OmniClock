//! Android entry point. `MainActivity` (a NativeActivity) starts this; the Java side
//! already opened the saved state in device-protected storage, so alarms also
//! work right after a reboot, before the phone is unlocked.

use std::ffi::c_void;
use std::ptr::null_mut;
use std::rc::Rc;

use jni_sys::{jobject, jvalue, JNIEnv, JavaVM, JNI_OK, JNI_VERSION_1_6};
use slint::android::AndroidApp;
use slint::ComponentHandle;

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
}

#[no_mangle]
fn android_main(app: AndroidApp) {
    if let Some(dir) = app.internal_data_path() {
        // Only used if the Java side did not open the state first.
        omniclock_core::api::init(dir);
    }
    if slint::android::init(app.clone()).is_err() {
        return;
    }
    let host = Rc::new(AndroidHost { app: app.clone() });
    let Ok(ui) = crate::start(host.clone()) else {
        return;
    };
    host.call_java("ready", "{}");
    let _ = ui.run();
}
