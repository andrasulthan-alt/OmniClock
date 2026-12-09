package app.omniclock;

import android.app.Activity;
import android.app.Service;
import android.content.Context;
import android.content.Intent;

/**
 * OmniClock's code is Rust (libomniclock.so, rust/app/src/droid.rs). Android starts apps
 * through Java classes only, so each of these small classes passes straight to Rust here.
 */
final class Native {
    // Activity events.
    static final int CREATE = 0;
    static final int CREATED = 1;
    static final int NEW_INTENT = 2;
    static final int RESUME = 3;
    static final int CONFIG = 4;
    static final int PERMISSIONS = 5;
    static final int RESULT = 6;

    // Where a broadcast came from.
    static final int ALARM = 0;
    static final int BOOT = 1;
    static final int WIDGETS = 2;

    static {
        System.loadLibrary("omniclock");
    }

    private Native() {
    }

    static native void start(Context ctx);

    static native void activity(Activity a, int event, int code, int result, Intent intent);

    static native int service(Service s, Intent intent, boolean destroy);

    static native void receive(Context ctx, Intent intent, int from);

    static native void callback(long id, Object arg);
}
