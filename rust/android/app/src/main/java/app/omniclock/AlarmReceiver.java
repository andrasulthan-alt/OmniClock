package app.omniclock;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/** An alarm or the timer went off, or a notification button was pressed. */
public final class AlarmReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context ctx, Intent intent) {
        Native.receive(ctx, intent, Native.ALARM);
    }
}
