package app.omniclock;

import android.app.AlarmManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.os.Build;

import org.json.JSONObject;

/** Hands the next alarm and the timer to Android's AlarmManager. Rust decides the times. */
final class Scheduler {
    static final String ACTION_FIRE = "app.omniclock.FIRE";
    private static final int REQ_ALARM = 1;
    private static final int REQ_TIMER = 2;

    private Scheduler() {
    }

    static PendingIntent fire(Context ctx, String kind, int id) {
        Intent i = new Intent(ctx, AlarmReceiver.class)
                .setAction(ACTION_FIRE)
                .putExtra("kind", kind)
                .putExtra("id", id);
        int req = "timer".equals(kind) ? REQ_TIMER : REQ_ALARM;
        return PendingIntent.getBroadcast(ctx, req, i, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    private static PendingIntent openApp(Context ctx) {
        Intent i = new Intent(ctx, MainActivity.class).setFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        return PendingIntent.getActivity(ctx, 0, i, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    static void reschedule(Context ctx) {
        AlarmManager am = ctx.getSystemService(AlarmManager.class);
        if (am == null) {
            return;
        }
        JSONObject s = Native.call("schedule", Native.args("now", System.currentTimeMillis()));

        JSONObject alarm = s.optJSONObject("alarm");
        if (alarm != null && alarm.optLong("at", 0) > 0) {
            PendingIntent pi = fire(ctx, "alarm", alarm.optInt("id", 0));
            try {
                // Shows the alarm icon in the status bar and wakes the phone even in Doze.
                am.setAlarmClock(new AlarmManager.AlarmClockInfo(alarm.optLong("at"), openApp(ctx)), pi);
            } catch (SecurityException e) {
                am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, alarm.optLong("at"), pi);
            }
        } else {
            am.cancel(fire(ctx, "alarm", 0));
        }

        long timerAt = s.optLong("timer_at", 0);
        PendingIntent tp = fire(ctx, "timer", 0);
        if (timerAt > 0) {
            boolean exact = Build.VERSION.SDK_INT < Build.VERSION_CODES.S || am.canScheduleExactAlarms();
            try {
                if (exact) {
                    am.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, timerAt, tp);
                } else {
                    am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, timerAt, tp);
                }
            } catch (SecurityException e) {
                am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, timerAt, tp);
            }
        } else {
            am.cancel(tp);
        }
    }
}
