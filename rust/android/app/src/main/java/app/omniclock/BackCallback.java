package app.omniclock;

import android.window.OnBackInvokedCallback;

/** Android 13+: Back. Only loaded on those versions. */
final class BackCallback implements OnBackInvokedCallback {
    private final long id;

    BackCallback(long id) {
        this.id = id;
    }

    @Override
    public void onBackInvoked() {
        Native.callback(id, null);
    }
}
