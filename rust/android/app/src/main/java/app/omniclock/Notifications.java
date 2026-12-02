package app.omniclock;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;

final class Notifications {
    static final int ID_RINGING = 1;
    private static final int ID_MISSED = 2;
    private static final String CH_RING = "ringing";
    private static final String CH_MISSED = "missed";
    static final String ACTION_RING = "app.omniclock.RING";
    /** Not exported, so only this app can open the ringing screen. */
    static final String RING_ALIAS = "app.omniclock.Ring";

    private Notifications() {
    }

    static void createChannels(Context ctx) {
        NotificationManager nm = ctx.getSystemService(NotificationManager.class);
        if (nm == null) {
            return;
        }
        NotificationChannel ring = new NotificationChannel(CH_RING, "Ringing alarms and timers", NotificationManager.IMPORTANCE_HIGH);
        ring.setSound(null, null); // the alarm sound is played by OmniClock itself
        ring.enableVibration(false);
        ring.setLockscreenVisibility(Notification.VISIBILITY_PUBLIC);
        nm.createNotificationChannel(ring);
        NotificationChannel missed = new NotificationChannel(CH_MISSED, "Missed alarms", NotificationManager.IMPORTANCE_DEFAULT);
        nm.createNotificationChannel(missed);
    }

    private static PendingIntent button(Context ctx, String action, String kind, int id) {
        Intent i = new Intent(ctx, AlarmReceiver.class).setAction(action).putExtra("kind", kind).putExtra("id", id);
        return PendingIntent.getBroadcast(ctx, action.hashCode(), i, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    static Intent ringScreen(Context ctx, String kind, int id, String label) {
        return new Intent(ACTION_RING)
                .setClassName(ctx, RING_ALIAS)
                .putExtra("kind", kind)
                .putExtra("id", id)
                .putExtra("label", label)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_NO_USER_ACTION);
    }

    static Notification ringing(Context ctx, String kind, int id, String label, String time) {
        boolean timer = "timer".equals(kind);
        PendingIntent screen = PendingIntent.getActivity(ctx, 3, ringScreen(ctx, kind, id, label),
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
        return new Notification.Builder(ctx, CH_RING)
                .setSmallIcon(R.drawable.ic_stat_alarm)
                .setContentTitle(timer ? "Time's up" : label)
                .setContentText(timer ? "Timer" : time)
                .setCategory(timer ? Notification.CATEGORY_ALARM : Notification.CATEGORY_ALARM)
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .setOngoing(true)
                .setShowWhen(false)
                .setContentIntent(screen)
                .setFullScreenIntent(screen, true)
                .addAction(new Notification.Action.Builder(null, timer ? "+1:00" : "Snooze",
                        button(ctx, AlarmReceiver.ACTION_SNOOZE, kind, id)).build())
                .addAction(new Notification.Action.Builder(null, timer ? "Stop" : "Dismiss",
                        button(ctx, AlarmReceiver.ACTION_DISMISS, kind, id)).build())
                .build();
    }

    static void missed(Context ctx, String label) {
        NotificationManager nm = ctx.getSystemService(NotificationManager.class);
        if (nm == null) {
            return;
        }
        Intent open = new Intent(ctx, MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        nm.notify(ID_MISSED, new Notification.Builder(ctx, CH_MISSED)
                .setSmallIcon(R.drawable.ic_stat_alarm)
                .setContentTitle("Missed alarm")
                .setContentText(label)
                .setAutoCancel(true)
                .setContentIntent(PendingIntent.getActivity(ctx, 4, open, PendingIntent.FLAG_IMMUTABLE))
                .build());
    }
}
