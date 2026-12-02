package app.omniclock;

import android.app.Notification;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.media.MediaPlayer;
import android.media.RingtoneManager;
import android.media.ToneGenerator;
import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.os.VibratorManager;
import android.provider.Settings;

import org.json.JSONException;
import org.json.JSONObject;

/** Plays the alarm sound and vibrates while an alarm or the timer rings. */
public final class AlarmService extends Service {
    private static final AudioAttributes ALARM_AUDIO = new AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_ALARM)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build();

    private final Handler handler = new Handler(Looper.getMainLooper());
    private MediaPlayer player;
    private ToneGenerator tone;
    private Vibrator vibrator;
    private PowerManager.WakeLock wakeLock;
    private AudioFocusRequest focus;
    private String kind = "alarm";
    private int id;
    private String label = "";
    private float volume = 1f;
    private boolean ringing;

    static void start(Context ctx, JSONObject info) {
        Intent i = new Intent(ctx, AlarmService.class).putExtra("info", info.toString());
        try {
            ctx.startForegroundService(i);
        } catch (RuntimeException e) {
            // Android 12+ refuses this when the wake-up was not an exact alarm (exact
            // alarms switched off in settings). Still show the ringing notification.
            NotificationManager nm = ctx.getSystemService(NotificationManager.class);
            if (nm != null) {
                String kind = "timer".equals(info.optString("kind")) ? "timer" : "alarm";
                nm.notify(Notifications.ID_RINGING, Notifications.ringing(ctx, kind, info.optInt("id", 0),
                        info.optString("label", "Alarm"), info.optString("title", "")));
            }
        }
    }

    static void stop(Context ctx) {
        ctx.stopService(new Intent(ctx, AlarmService.class));
        NotificationManager nm = ctx.getSystemService(NotificationManager.class);
        if (nm != null) {
            nm.cancel(Notifications.ID_RINGING);
        }
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        JSONObject info;
        try {
            info = new JSONObject(intent == null ? "{}" : String.valueOf(intent.getStringExtra("info")));
        } catch (JSONException e) {
            info = new JSONObject();
        }
        stopSound();
        String newKind = "timer".equals(info.optString("kind")) ? "timer" : "alarm";
        int newId = info.optInt("id", 0);
        if (ringing && (!newKind.equals(kind) || newId != id)) {
            // Something else starts ringing while this one still rings: this one ends
            // like an unanswered ring, so it is not left half-finished.
            Native.call("dismiss", Native.args("kind", kind, "id", id));
            if ("alarm".equals(kind)) {
                Notifications.missed(this, label);
            }
        }
        ringing = true;
        kind = newKind;
        id = newId;
        label = info.optString("label", "Alarm");

        Notification n = Notifications.ringing(this, kind, id, label, info.optString("title", ""));
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(Notifications.ID_RINGING, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
        } else {
            startForeground(Notifications.ID_RINGING, n);
        }

        int silence = Math.max(1, Math.min(60, info.optInt("silence_minutes", 10)));
        PowerManager pm = getSystemService(PowerManager.class);
        if (pm != null) {
            wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "OmniClock:ring");
            wakeLock.acquire((silence + 1) * 60_000L);
        }
        play(info.isNull("ringtone") ? null : info.optString("ringtone", null), info.optInt("crescendo_seconds", 0));
        if (info.optBoolean("vibrate", true)) {
            vibrate();
        }
        // If the app is open, it shows its own ringing screen.
        Native.call("ring_ui", Native.args("kind", kind, "id", id, "label", label));
        handler.postDelayed(this::silenceByItself, silence * 60_000L);
        return START_NOT_STICKY;
    }

    private void silenceByItself() {
        Native.call("dismiss", Native.args("kind", kind, "id", id));
        Native.call("ring_close", (JSONObject) null);
        if ("alarm".equals(kind)) {
            Notifications.missed(this, label);
        }
        Scheduler.reschedule(this);
        stopSelf();
    }

    private void play(String ringtone, int crescendoSeconds) {
        AudioManager am = getSystemService(AudioManager.class);
        if (am != null) {
            focus = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT).setAudioAttributes(ALARM_AUDIO).build();
            am.requestAudioFocus(focus);
        }
        Uri[] choices = {
                ringtone == null || ringtone.isEmpty() ? null : Uri.parse(ringtone),
                RingtoneManager.getActualDefaultRingtoneUri(this, RingtoneManager.TYPE_ALARM),
                Settings.System.DEFAULT_ALARM_ALERT_URI,
                RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE),
        };
        for (Uri u : choices) {
            if (u == null) {
                continue;
            }
            MediaPlayer p = new MediaPlayer();
            try {
                p.setAudioAttributes(ALARM_AUDIO);
                p.setDataSource(this, u);
                p.setLooping(true);
                p.prepare();
                volume = crescendoSeconds > 0 ? 0.05f : 1f;
                p.setVolume(volume, volume);
                p.start();
                player = p;
                break;
            } catch (Exception e) {
                p.release();
            }
        }
        if (player == null) {
            // No sound file can be read (for example before the first unlock): beep instead.
            try {
                tone = new ToneGenerator(AudioManager.STREAM_ALARM, ToneGenerator.MAX_VOLUME);
                beep();
            } catch (RuntimeException ignored) {
            }
            return;
        }
        if (crescendoSeconds > 0) {
            float step = 0.95f / (crescendoSeconds * 4f);
            handler.post(new Runnable() {
                @Override
                public void run() {
                    if (player == null || volume >= 1f) {
                        return;
                    }
                    volume = Math.min(1f, volume + step);
                    player.setVolume(volume, volume);
                    handler.postDelayed(this, 250);
                }
            });
        }
    }

    private void beep() {
        if (tone == null) {
            return;
        }
        tone.startTone(ToneGenerator.TONE_CDMA_ALERT_CALL_GUARD, 600);
        handler.postDelayed(this::beep, 1200);
    }

    private void vibrate() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            VibratorManager vm = getSystemService(VibratorManager.class);
            vibrator = vm == null ? null : vm.getDefaultVibrator();
        } else {
            vibrator = getSystemService(Vibrator.class);
        }
        if (vibrator != null && vibrator.hasVibrator()) {
            vibrator.vibrate(VibrationEffect.createWaveform(new long[]{0, 700, 500}, 0), ALARM_AUDIO);
        }
    }

    private void stopSound() {
        handler.removeCallbacksAndMessages(null);
        if (player != null) {
            try {
                player.stop();
            } catch (IllegalStateException ignored) {
            }
            player.release();
            player = null;
        }
        if (tone != null) {
            tone.release();
            tone = null;
        }
        if (vibrator != null) {
            vibrator.cancel();
            vibrator = null;
        }
        AudioManager am = getSystemService(AudioManager.class);
        if (am != null && focus != null) {
            am.abandonAudioFocusRequest(focus);
            focus = null;
        }
        if (wakeLock != null && wakeLock.isHeld()) {
            wakeLock.release();
        }
        wakeLock = null;
    }

    @Override
    public void onDestroy() {
        stopSound();
        stopForeground(STOP_FOREGROUND_REMOVE);
        super.onDestroy();
    }
}
