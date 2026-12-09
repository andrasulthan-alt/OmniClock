package app.omniclock;

import android.content.DialogInterface;
import android.text.Editable;
import android.text.TextWatcher;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowInsets;
import android.widget.TextView;

/** Something Android calls back (a button, typed text, a timer); Rust runs it. */
final class Callback implements Runnable, TextWatcher, TextView.OnEditorActionListener,
        DialogInterface.OnClickListener, DialogInterface.OnShowListener,
        DialogInterface.OnDismissListener, View.OnApplyWindowInsetsListener {
    private final long id;

    Callback(long id) {
        this.id = id;
    }

    @Override
    public void run() {
        Native.callback(id, null);
    }

    @Override
    public void beforeTextChanged(CharSequence s, int start, int count, int after) {
    }

    @Override
    public void onTextChanged(CharSequence s, int start, int before, int count) {
    }

    @Override
    public void afterTextChanged(Editable s) {
        Native.callback(id, s);
    }

    @Override
    public boolean onEditorAction(TextView v, int action, KeyEvent event) {
        Native.callback(id, v);
        return true;
    }

    @Override
    public void onClick(DialogInterface d, int which) {
        Native.callback(id, d);
    }

    @Override
    public void onShow(DialogInterface d) {
        Native.callback(id, d);
    }

    @Override
    public void onDismiss(DialogInterface d) {
        Native.callback(id, d);
    }

    @Override
    public WindowInsets onApplyWindowInsets(View v, WindowInsets insets) {
        Native.callback(id, v);
        return v.onApplyWindowInsets(insets);
    }
}
