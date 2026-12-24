package com.folio.pdf;

import android.app.NativeActivity;
import android.content.ClipData;
import android.content.ComponentName;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.view.KeyEvent;
import android.view.WindowManager;

import java.io.File;

/**
 * Folio's activity: the stock NativeActivity, plus what it lacks.
 *
 * Folio runs as a single task, so "Open with" while it is already running
 * arrives here instead of starting it. NativeActivity ignores that; keeping
 * the intent lets the Rust side find the document when Folio comes forward.
 *
 * It also opens the system share sheet for a PDF, turns the screen
 * sideways for the signature pad, gives the launcher icon the app's
 * accent colour, keeps the screen on while reading and lets the volume
 * buttons turn pages (all called from Rust).
 */
public class FolioActivity extends NativeActivity {
    /** The launcher entries, one per accent (aliases of this activity in the
     *  manifest, each with its icon); only one is enabled at a time. */
    private static final String[] ICONS = {"Gold", "Teal", "Slate", "Lavender", "Terracotta"};
    /** The one wanted, once Rust has said; applied when Folio is left. */
    private volatile String wantIcon;

    /** The accent's key: "" (gold), "teal", "slate", "lavender" or "terracotta". */
    public void setLauncherIcon(String key) {
        wantIcon = key == null || key.isEmpty() ? "Gold" : Character.toUpperCase(key.charAt(0)) + key.substring(1);
    }

    /** Switched only once Folio is out of sight: the launcher redraws its
     *  icon then, and nothing is lost if it restarts Folio in doing so. */
    @Override
    protected void onStop() {
        super.onStop();
        applyLauncherIcon();
    }

    private void applyLauncherIcon() {
        String want = wantIcon;
        if (want == null) {
            return;
        }
        PackageManager pm = getPackageManager();
        try {
            // The new one first, so there's always a way into Folio.
            for (int pass = 0; pass < 2; pass++) {
                for (String n : ICONS) {
                    boolean on = n.equals(want);
                    if (on != (pass == 0)) {
                        continue;
                    }
                    ComponentName c = new ComponentName(this, "com.folio.pdf.Launcher" + n);
                    int s = pm.getComponentEnabledSetting(c);
                    // Untouched, the gold one is on and the others off (manifest).
                    boolean now = s == PackageManager.COMPONENT_ENABLED_STATE_DEFAULT ? n.equals("Gold") : s == PackageManager.COMPONENT_ENABLED_STATE_ENABLED;
                    if (now != on) {
                        pm.setComponentEnabledSetting(c, on ? PackageManager.COMPONENT_ENABLED_STATE_ENABLED : PackageManager.COMPONENT_ENABLED_STATE_DISABLED, PackageManager.DONT_KILL_APP);
                    }
                }
            }
        } catch (RuntimeException e) {
            // An icon that stays as it was is no reason to fail.
        }
    }

    /** Set from Rust: a document is open and volume paging is on. */
    private volatile boolean volumePaging;

    /** Rust's side of a volume button: 1 is the next page, -1 the previous. */
    private static native void volumeKey(int dir);

    public void setVolumePaging(boolean on) {
        volumePaging = on;
    }

    /** Volume buttons reach here when the native side leaves them unhandled
     *  (winit does, so the system can change the volume). While reading they
     *  turn pages instead, holding one down turns page after page, and the
     *  volume panel doesn't show. */
    @Override
    public boolean dispatchKeyEvent(KeyEvent e) {
        int code = e.getKeyCode();
        if (volumePaging && (code == KeyEvent.KEYCODE_VOLUME_DOWN || code == KeyEvent.KEYCODE_VOLUME_UP)) {
            if (e.getAction() == KeyEvent.ACTION_DOWN) {
                try {
                    volumeKey(code == KeyEvent.KEYCODE_VOLUME_DOWN ? 1 : -1);
                } catch (UnsatisfiedLinkError err) {
                    volumePaging = false;
                    return super.dispatchKeyEvent(e);
                }
            }
            return true;
        }
        return super.dispatchKeyEvent(e);
    }

    /** Keep the screen from dimming and locking while reading. */
    public void setKeepScreenOn(boolean on) {
        runOnUiThread(() -> {
            if (on) {
                getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            } else {
                getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            }
        });
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
    }

    /** Share the document at `path`, named `name` ("Notes.pdf") for the other app. */
    public void share(String path, String name) {
        Uri uri = ShareProvider.uriFor(new File(path), name);
        Intent send = new Intent(Intent.ACTION_SEND);
        String type = ShareProvider.typeOf(path);
        send.setType(type != null ? type : "application/pdf");
        send.putExtra(Intent.EXTRA_STREAM, uri);
        send.putExtra(Intent.EXTRA_TITLE, name);
        // The clip carries the read permission through the share sheet.
        send.setClipData(ClipData.newRawUri(name, uri));
        send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        Intent chooser = Intent.createChooser(send, null);
        chooser.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        runOnUiThread(() -> startActivity(chooser));
    }

    /** Hold the screen sideways (signing), or let it follow the device again. */
    public void setLandscape(boolean on) {
        runOnUiThread(() -> setRequestedOrientation(on
                ? ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                : ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED));
    }
}
