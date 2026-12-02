package app.omniclock;

import android.app.Application;
import android.content.Context;

/** Opens the saved state (in device-protected storage, so alarms work before the first unlock). */
public final class OmniApp extends Application {
    private static boolean started;

    @Override
    public void onCreate() {
        super.onCreate();
        init(this);
    }

    static synchronized void init(Context ctx) {
        if (started) {
            return;
        }
        started = true;
        Context app = ctx.getApplicationContext();
        Context safe = app.createDeviceProtectedStorageContext();
        Native.call("init", Native.args("dir", safe.getFilesDir().getAbsolutePath()));
        Notifications.createChannels(app);
        Migration.runOnce(app);
    }
}
