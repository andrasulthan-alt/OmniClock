package app.omniclock;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/** Minute tick for the widgets. */
public final class WidgetTicker extends BroadcastReceiver {
    @Override
    public void onReceive(Context ctx, Intent intent) {
        Native.receive(ctx, intent, Native.WIDGETS);
    }
}
