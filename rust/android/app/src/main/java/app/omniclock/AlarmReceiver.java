package app.omniclock;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

import org.json.JSONObject;

/** An alarm or the timer went off, or a notification button was pressed. */
public final class AlarmReceiver extends BroadcastReceiver {
    static final String ACTION_DISMISS = "app.omniclock.DISMISS";
    static final String ACTION_SNOOZE = "app.omniclock.SNOOZE";

    @Override
    public void onReceive(Context ctx, Intent intent) {
        OmniApp.init(ctx);
        String action = intent.getAction();
        String kind = "timer".equals(intent.getStringExtra("kind")) ? "timer" : "alarm";
        int id = intent.getIntExtra("id", 0);
        if (Scheduler.ACTION_FIRE.equals(action)) {
            JSONObject info = Native.call("fired", Native.args("kind", kind, "id", id, "now", System.currentTimeMillis()));
            if (info.optBoolean("ring", false)) {
                AlarmService.start(ctx, info);
            }
        } else if (ACTION_DISMISS.equals(action) || ACTION_SNOOZE.equals(action)) {
            Native.call(ACTION_DISMISS.equals(action) ? "dismiss" : "snooze", Native.args("kind", kind, "id", id));
            Native.call("ring_close", (JSONObject) null);
            AlarmService.stop(ctx);
        }
        Scheduler.reschedule(ctx);
    }
}
