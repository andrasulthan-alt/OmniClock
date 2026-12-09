package app.omniclock;

import android.app.Service;
import android.content.Intent;
import android.os.IBinder;

/** Plays the alarm sound and vibrates while an alarm or the timer rings. */
public final class AlarmService extends Service {
    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        return Native.service(this, intent, false);
    }

    @Override
    public void onDestroy() {
        Native.service(this, null, true);
        super.onDestroy();
    }
}
