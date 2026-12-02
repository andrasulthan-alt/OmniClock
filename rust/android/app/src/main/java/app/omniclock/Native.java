package app.omniclock;

import android.graphics.Bitmap;

import org.json.JSONException;
import org.json.JSONObject;

/** The Rust library (libomniclock.so). Everything crosses as JSON text or pixel arrays. */
final class Native {
    static {
        System.loadLibrary("omniclock");
    }

    private Native() {
    }

    static native String call(String method, String json);

    /** Dot-matrix text. Returns [width, height, ARGB pixels…]. */
    static native int[] renderText(String text, int heightPx, int color, int accentFrom, int accent);

    /** Analog dot dial. Returns [width, height, ARGB pixels…]. */
    static native int[] renderAnalog(int sizePx, int hour, int minute, int dots, int hand);

    static JSONObject call(String method, JSONObject args) {
        try {
            return new JSONObject(call(method, args == null ? "{}" : args.toString()));
        } catch (JSONException | RuntimeException e) {
            return new JSONObject();
        }
    }

    static JSONObject args(Object... pairs) {
        JSONObject o = new JSONObject();
        try {
            for (int i = 0; i + 1 < pairs.length; i += 2) {
                o.put((String) pairs[i], pairs[i + 1] == null ? JSONObject.NULL : pairs[i + 1]);
            }
        } catch (JSONException ignored) {
        }
        return o;
    }

    static Bitmap bitmap(int[] data) {
        if (data == null || data.length < 2) {
            return null;
        }
        int w = data[0];
        int h = data[1];
        if (w <= 0 || h <= 0 || data.length < 2 + (long) w * h) {
            return null;
        }
        return Bitmap.createBitmap(data, 2, w, w, h, Bitmap.Config.ARGB_8888);
    }
}
