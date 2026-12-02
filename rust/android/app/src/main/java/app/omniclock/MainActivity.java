package app.omniclock;

import android.Manifest;
import android.app.AlertDialog;
import android.app.NativeActivity;
import android.app.NotificationManager;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Color;
import android.media.Ringtone;
import android.media.RingtoneManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.Settings;
import android.text.Editable;
import android.text.InputFilter;
import android.text.TextWatcher;
import android.text.format.DateFormat;
import android.view.Gravity;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.window.OnBackInvokedDispatcher;

import org.json.JSONException;
import org.json.JSONObject;

/** Hosts the Rust UI (android_main in libomniclock.so). */
public final class MainActivity extends NativeActivity {
    private static final int REQ_SOUND = 7;
    private static final int REQ_NOTIFY = 8;

    @Override
    protected void onCreate(Bundle state) {
        OmniApp.init(this);
        // Before the UI starts, so it opens straight on the ringing screen.
        handleRing(getIntent());
        sendEnv();
        super.onCreate(state);
        Window w = getWindow();
        w.setStatusBarColor(Color.TRANSPARENT);
        w.setNavigationBarColor(Color.TRANSPARENT);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            w.setDecorFitsSystemWindows(false);
        }
        applyBars(isDark());
        // The screens are drawn edge to edge; tell them how much room the bars take.
        w.getDecorView().setOnApplyWindowInsetsListener((v, insets) -> {
            sendInsets();
            return v.onApplyWindowInsets(insets);
        });
        if (Build.VERSION.SDK_INT >= 33) {
            // Android 13+ no longer sends Back as a key to the app: the UI closes its top
            // layer, or tells us to leave when there is nothing left to close.
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                    OnBackInvokedDispatcher.PRIORITY_DEFAULT, () -> Native.call("back", (JSONObject) null));
        }
        askPermissions();
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        handleRing(intent);
    }

    @Override
    protected void onResume() {
        super.onResume();
        sendEnv();
        sendInsets();
        applyBars(isDark());
        Scheduler.reschedule(this);
    }

    @Override
    public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        sendEnv();
        sendInsets();
        applyBars(isDark());
    }

    private void handleRing(Intent i) {
        // Only our own ringing notification may open the ringing screen. It comes in
        // through the Ring alias, which other apps cannot start.
        if (i == null || !Notifications.ACTION_RING.equals(i.getAction()) || i.getComponent() == null
                || !Notifications.RING_ALIAS.equals(i.getComponent().getClassName())) {
            return;
        }
        Native.call("ring_ui", Native.args(
                "kind", i.getStringExtra("kind"),
                "id", i.getIntExtra("id", 0),
                "label", i.getStringExtra("label")));
        showOverLockScreen(true);
    }

    private void showOverLockScreen(boolean on) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
            setShowWhenLocked(on);
            setTurnScreenOn(on);
        } else if (on) {
            getWindow().addFlags(WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED | WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON);
        } else {
            getWindow().clearFlags(WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED | WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON);
        }
    }

    private boolean systemNight() {
        return (getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    private boolean isDark() {
        String theme = Native.call("theme", (JSONObject) null).optString("theme", "system");
        return "dark".equals(theme) || (!"light".equals(theme) && systemNight());
    }

    /**
     * Room taken by the status bar, the navigation bar and the camera cutout. The insets a
     * listener receives may already be used up by a parent view (they then read as zero
     * when drawing edge to edge), so the window manager is asked instead, like Slint does.
     */
    @SuppressWarnings("deprecation")
    private void sendInsets() {
        int top;
        int bottom;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            WindowInsets wi = getWindowManager().getCurrentWindowMetrics().getWindowInsets();
            android.graphics.Insets i = android.graphics.Insets.max(
                    wi.getInsets(WindowInsets.Type.systemBars()),
                    wi.getInsets(WindowInsets.Type.displayCutout()));
            top = i.top;
            bottom = i.bottom;
        } else {
            WindowInsets wi = getWindow().getDecorView().getRootWindowInsets();
            if (wi == null) {
                return;
            }
            top = wi.getStableInsetTop();
            bottom = wi.getStableInsetBottom();
        }
        Native.call("insets", Native.args("top", top, "bottom", bottom));
    }

    /** A line of text typed in Android's own text box; it goes back to Rust as "text". */
    private void editText(String key, String title, String text, int max, boolean live) {
        EditText input = new EditText(this);
        input.setSingleLine(true);
        input.setFilters(new InputFilter[]{new InputFilter.LengthFilter(Math.max(1, Math.min(max, 100)))});
        input.setText(text);
        input.setSelection(input.getText().length());
        input.setImeOptions(live ? EditorInfo.IME_ACTION_SEARCH : EditorInfo.IME_ACTION_DONE);
        int pad = Math.round(20 * getResources().getDisplayMetrics().density);
        FrameLayout box = new FrameLayout(this);
        box.setPadding(pad, pad / 2, pad, 0);
        box.addView(input);

        int theme = isDark() ? android.R.style.Theme_DeviceDefault_Dialog_Alert : android.R.style.Theme_DeviceDefault_Light_Dialog_Alert;
        AlertDialog dialog = new AlertDialog.Builder(this, theme)
                .setTitle(title)
                .setView(box)
                .setPositiveButton("Done", (d, which) -> sendText(key, input))
                .setNegativeButton("Cancel", null)
                .create();
        if (live) {
            // Search as you type; the results show under the box.
            input.addTextChangedListener(new TextWatcher() {
                @Override
                public void beforeTextChanged(CharSequence s, int a, int b, int c) {
                }

                @Override
                public void onTextChanged(CharSequence s, int a, int b, int c) {
                }

                @Override
                public void afterTextChanged(Editable s) {
                    sendText(key, input);
                }
            });
        }
        input.setOnEditorActionListener((v, action, event) -> {
            sendText(key, input);
            dialog.dismiss();
            return true;
        });
        Window dw = dialog.getWindow();
        if (dw != null) {
            dw.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE);
            if (live) {
                dw.setGravity(Gravity.TOP);
            }
        }
        dialog.setOnShowListener(d -> input.requestFocus());
        dialog.show();
    }

    private static void sendText(String key, EditText input) {
        Native.call("text", Native.args("key", key, "text", input.getText().toString()));
    }

    private void sendEnv() {
        Native.call("env", Native.args("is24", DateFormat.is24HourFormat(this), "night", systemNight()));
    }

    @SuppressWarnings("deprecation")
    private void applyBars(boolean dark) {
        Window w = getWindow();
        w.getDecorView().setBackgroundColor(dark ? Color.BLACK : Color.rgb(0xf2, 0xf2, 0xf2));
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            WindowInsetsController c = w.getInsetsController();
            if (c != null) {
                int light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                c.setSystemBarsAppearance(dark ? 0 : light, light);
            }
        } else {
            int flags = dark ? 0 : View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
            w.getDecorView().setSystemUiVisibility(flags);
            w.setStatusBarColor(dark ? Color.BLACK : Color.rgb(0xf2, 0xf2, 0xf2));
            w.setNavigationBarColor(dark ? Color.BLACK : Color.rgb(0xf2, 0xf2, 0xf2));
        }
    }

    private void askPermissions() {
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS}, REQ_NOTIFY);
            return;
        }
        askFullScreenOnce();
    }

    @Override
    public void onRequestPermissionsResult(int req, String[] perms, int[] results) {
        super.onRequestPermissionsResult(req, perms, results);
        if (req == REQ_NOTIFY) {
            askFullScreenOnce();
        }
    }

    /** Android 14+: the ringing screen over the lock screen needs this switch on. Asked once. */
    private void askFullScreenOnce() {
        if (Build.VERSION.SDK_INT < 34) {
            return;
        }
        NotificationManager nm = getSystemService(NotificationManager.class);
        SharedPreferences p = createDeviceProtectedStorageContext().getSharedPreferences("shell", MODE_PRIVATE);
        if (nm == null || nm.canUseFullScreenIntent() || p.getBoolean("asked_fsi", false)) {
            return;
        }
        p.edit().putBoolean("asked_fsi", true).apply();
        try {
            startActivity(new Intent(Settings.ACTION_MANAGE_APP_USE_FULL_SCREEN_INTENT, Uri.parse("package:" + getPackageName())));
        } catch (RuntimeException ignored) {
        }
    }

    /** Called by Rust on its own thread. */
    @SuppressWarnings("unused")
    public void fromRust(String method, String args) {
        runOnUiThread(() -> handle(method, args));
    }

    private void handle(String method, String args) {
        JSONObject a;
        try {
            a = new JSONObject(args == null ? "{}" : args);
        } catch (JSONException e) {
            a = new JSONObject();
        }
        switch (method) {
            case "reschedule":
                Scheduler.reschedule(this);
                break;
            case "stop_ringing":
                AlarmService.stop(this);
                showOverLockScreen(false);
                break;
            case "theme":
                applyBars(a.optBoolean("dark", true));
                break;
            case "exit":
                moveTaskToBack(true);
                break;
            case "edit_text":
                if (!isFinishing()) {
                    editText(a.optString("key", ""), a.optString("title", ""), a.optString("text", ""),
                            a.optInt("max", 60), a.optBoolean("live", false));
                }
                break;
            case "pick_sound":
                pickSound(a.isNull("uri") ? null : a.optString("uri", null));
                break;
            case "open_url":
                String url = a.optString("url", "");
                if (url.startsWith("https://")) {
                    try {
                        startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url)));
                    } catch (RuntimeException ignored) {
                    }
                }
                break;
            default:
                break;
        }
    }

    @SuppressWarnings("deprecation")
    private void pickSound(String current) {
        Intent i = new Intent(RingtoneManager.ACTION_RINGTONE_PICKER)
                .putExtra(RingtoneManager.EXTRA_RINGTONE_TYPE, RingtoneManager.TYPE_ALARM)
                .putExtra(RingtoneManager.EXTRA_RINGTONE_SHOW_DEFAULT, true)
                .putExtra(RingtoneManager.EXTRA_RINGTONE_SHOW_SILENT, false)
                .putExtra(RingtoneManager.EXTRA_RINGTONE_DEFAULT_URI, Settings.System.DEFAULT_ALARM_ALERT_URI)
                .putExtra(RingtoneManager.EXTRA_RINGTONE_TITLE, "Alarm sound");
        i.putExtra(RingtoneManager.EXTRA_RINGTONE_EXISTING_URI,
                current == null ? Settings.System.DEFAULT_ALARM_ALERT_URI : Uri.parse(current));
        try {
            startActivityForResult(i, REQ_SOUND);
        } catch (RuntimeException ignored) {
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    protected void onActivityResult(int req, int result, Intent data) {
        super.onActivityResult(req, result, data);
        if (req != REQ_SOUND || result != RESULT_OK || data == null) {
            return;
        }
        Uri u = data.getParcelableExtra(RingtoneManager.EXTRA_RINGTONE_PICKED_URI);
        String uri = "";
        String name = "";
        if (u != null && !u.equals(Settings.System.DEFAULT_ALARM_ALERT_URI)) {
            uri = u.toString();
            try {
                Ringtone r = RingtoneManager.getRingtone(this, u);
                name = r == null ? "" : r.getTitle(this);
            } catch (RuntimeException ignored) {
            }
        }
        Native.call("sound_picked", Native.args("uri", uri, "name", name));
    }
}
