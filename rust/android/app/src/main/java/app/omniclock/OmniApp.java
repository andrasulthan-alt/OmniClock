package app.omniclock;

import android.app.Application;

public final class OmniApp extends Application {
    @Override
    public void onCreate() {
        super.onCreate();
        Native.start(this);
    }
}
