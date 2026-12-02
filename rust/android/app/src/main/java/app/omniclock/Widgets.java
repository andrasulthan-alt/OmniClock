package app.omniclock;

import android.app.AlarmManager;
import android.app.PendingIntent;
import android.appwidget.AppWidgetManager;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.res.Configuration;
import android.graphics.Bitmap;
import android.os.Bundle;
import android.text.format.DateFormat;
import android.util.TypedValue;
import android.view.View;
import android.widget.RemoteViews;

import java.util.Calendar;
import java.util.Locale;

/**
 * Home-screen widgets. The time is drawn by Rust as dot-matrix pixels, so it looks the
 * same on launchers that ignore app fonts, and is refreshed every minute.
 */
final class Widgets {
    private static final int RED_DARK = 0xffe8302e;
    private static final int RED_LIGHT = 0xffd71921;

    private Widgets() {
    }

    private static boolean dark(Context ctx) {
        return (ctx.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    private static PendingIntent open(Context ctx) {
        Intent i = new Intent(ctx, MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        return PendingIntent.getActivity(ctx, 10, i, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    private static int[] ids(Context ctx, Class<?> provider) {
        AppWidgetManager m = AppWidgetManager.getInstance(ctx);
        return m == null ? new int[0] : m.getAppWidgetIds(new ComponentName(ctx, provider));
    }

    private static int px(Context ctx, float dp) {
        return Math.round(TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, dp, ctx.getResources().getDisplayMetrics()));
    }

    /** Height of the widget in dp, from what the launcher reports. */
    private static int heightDp(AppWidgetManager m, int id, int fallback) {
        Bundle o = m.getAppWidgetOptions(id);
        int h = o == null ? 0 : o.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT, 0);
        return h > 0 ? h : fallback;
    }

    private static int widthDp(AppWidgetManager m, int id, int fallback) {
        Bundle o = m.getAppWidgetOptions(id);
        int w = o == null ? 0 : o.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH, 0);
        return w > 0 ? w : fallback;
    }

    static void updateAll(Context ctx) {
        AppWidgetManager m = AppWidgetManager.getInstance(ctx);
        if (m == null) {
            return;
        }
        int[] digital = ids(ctx, DigitalWidget.class);
        int[] vertical = ids(ctx, VerticalWidget.class);
        int[] analog = ids(ctx, AnalogWidget.class);
        Calendar now = Calendar.getInstance();
        boolean is24 = DateFormat.is24HourFormat(ctx);
        boolean dark = dark(ctx);
        int ink = dark ? 0xffffffff : 0xff111111;
        int red = dark ? RED_DARK : RED_LIGHT;
        int hour = now.get(Calendar.HOUR_OF_DAY);
        int minute = now.get(Calendar.MINUTE);
        int h12 = hour % 12 == 0 ? 12 : hour % 12;
        String mm = String.format(Locale.US, "%02d", minute);
        String hh = is24 ? String.format(Locale.US, "%02d", hour) : String.format(Locale.US, "%02d", h12);
        String date = DateFormat.format("EEEE, MMMM d", now).toString();
        String shortDate = DateFormat.format("EEE, MMM d", now).toString();
        String ampm = hour < 12 ? "AM" : "PM";

        for (int id : digital) {
            RemoteViews v = new RemoteViews(ctx.getPackageName(), R.layout.widget_digital);
            String time = (is24 ? hh : String.valueOf(h12)) + ":" + mm;
            int height = px(ctx, Math.max(36, Math.min(120, heightDp(m, id, 110) * 0.5f)));
            Bitmap b = Native.bitmap(Native.renderText(time, height, ink, time.indexOf(':') + 1, red));
            v.setImageViewBitmap(R.id.time, b);
            v.setContentDescription(R.id.time, time + (is24 ? "" : " " + ampm));
            v.setTextViewText(R.id.date, date);
            v.setTextColor(R.id.date, ink);
            v.setTextViewText(R.id.ampm, ampm);
            v.setTextColor(R.id.ampm, ink);
            v.setViewVisibility(R.id.ampm, is24 ? View.GONE : View.VISIBLE);
            v.setOnClickPendingIntent(R.id.root, open(ctx));
            m.updateAppWidget(id, v);
        }
        for (int id : vertical) {
            RemoteViews v = new RemoteViews(ctx.getPackageName(), R.layout.widget_vertical);
            int height = px(ctx, Math.max(28, Math.min(90, heightDp(m, id, 170) * 0.3f)));
            v.setImageViewBitmap(R.id.hours, Native.bitmap(Native.renderText(hh, height, ink, 2, ink)));
            v.setImageViewBitmap(R.id.minutes, Native.bitmap(Native.renderText(mm, height, red, 0, red)));
            v.setContentDescription(R.id.hours, hh + ":" + mm);
            v.setTextViewText(R.id.date, shortDate);
            v.setTextColor(R.id.date, dark ? 0xffcfcfd2 : 0xff444448);
            v.setOnClickPendingIntent(R.id.root, open(ctx));
            m.updateAppWidget(id, v);
        }
        for (int id : analog) {
            RemoteViews v = new RemoteViews(ctx.getPackageName(), R.layout.widget_analog);
            int size = px(ctx, Math.max(80, Math.min(260, Math.min(heightDp(m, id, 150), widthDp(m, id, 150)))));
            v.setImageViewBitmap(R.id.dial, Native.bitmap(Native.renderAnalog(size, hour, minute, ink, red)));
            v.setContentDescription(R.id.dial, hh + ":" + mm);
            v.setOnClickPendingIntent(R.id.root, open(ctx));
            m.updateAppWidget(id, v);
        }
        if (digital.length + vertical.length + analog.length > 0) {
            scheduleTick(ctx);
        }
    }

    /** Refresh at the start of the next minute. Not a wake-up alarm: it waits for the screen. */
    private static void scheduleTick(Context ctx) {
        AlarmManager am = ctx.getSystemService(AlarmManager.class);
        if (am == null) {
            return;
        }
        Intent i = new Intent(ctx, WidgetTicker.class);
        PendingIntent pi = PendingIntent.getBroadcast(ctx, 20, i, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
        long next = (System.currentTimeMillis() / 60_000L + 1) * 60_000L;
        try {
            am.setExact(AlarmManager.RTC, next, pi);
        } catch (SecurityException e) {
            am.set(AlarmManager.RTC, next, pi);
        }
    }
}
