package app.omniclock;

import android.app.NativeActivity;
import android.content.Intent;
import android.content.res.Configuration;
import android.os.Bundle;

/** Hosts the Rust screens (android_main in libomniclock.so). */
public final class MainActivity extends NativeActivity {
    @Override
    protected void onCreate(Bundle state) {
        Native.activity(this, Native.CREATE, 0, 0, getIntent());
        super.onCreate(state);
        Native.activity(this, Native.CREATED, 0, 0, null);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        Native.activity(this, Native.NEW_INTENT, 0, 0, intent);
    }

    @Override
    protected void onResume() {
        super.onResume();
        Native.activity(this, Native.RESUME, 0, 0, null);
    }

    @Override
    public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        Native.activity(this, Native.CONFIG, 0, 0, null);
    }

    @Override
    public void onRequestPermissionsResult(int req, String[] perms, int[] results) {
        super.onRequestPermissionsResult(req, perms, results);
        Native.activity(this, Native.PERMISSIONS, req, 0, null);
    }

    @Override
    @SuppressWarnings("deprecation")
    protected void onActivityResult(int req, int result, Intent data) {
        super.onActivityResult(req, result, data);
        Native.activity(this, Native.RESULT, req, result, data);
    }
}
