package app.omniclock;

import android.content.Context;
import android.database.Cursor;
import android.database.sqlite.SQLiteDatabase;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.File;

/** Copies the alarms of OmniClock 1.x once. Rust checks every value again. */
final class Migration {
    private Migration() {
    }

    static void runOnce(Context ctx) {
        if (!Native.call("needs_import", (JSONObject) null).optBoolean("needed", false)) {
            return;
        }
        File db = ctx.createDeviceProtectedStorageContext().getDatabasePath("alarms.db");
        if (!db.exists()) {
            db = ctx.getDatabasePath("alarms.db");
        }
        JSONArray rows = new JSONArray();
        if (db.exists()) {
            String[] cols = {"hour", "minutes", "daysofweek", "enabled", "vibrate", "label", "ringtone"};
            try (SQLiteDatabase d = SQLiteDatabase.openDatabase(db.getPath(), null, SQLiteDatabase.OPEN_READONLY);
                 Cursor c = d.query("alarm_templates", cols, null, null, null, null, "hour, minutes")) {
                while (c.moveToNext() && rows.length() < 100) {
                    rows.put(Native.args(
                            "hour", c.getInt(0),
                            "minutes", c.getInt(1),
                            "days_of_week", c.getInt(2),
                            "enabled", c.getInt(3),
                            "vibrate", c.getInt(4),
                            "label", c.isNull(5) ? "" : c.getString(5),
                            "ringtone", c.isNull(6) ? null : c.getString(6)));
                }
            } catch (RuntimeException e) {
                // Not readable right now (for example before the first unlock): try again next start.
                return;
            }
        }
        Native.call("import_v1", Native.args("alarms", rows));
    }
}
