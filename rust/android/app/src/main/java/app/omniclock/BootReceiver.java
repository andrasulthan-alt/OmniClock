package app.omniclock;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/** After a reboot, an update, or a clock or time zone change: schedule again. */
public final class BootReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context ctx, Intent intent) {
        Native.receive(ctx, intent, Native.BOOT);
    }
}
