package com.folio.pdf;

import android.app.NativeActivity;
import android.content.ClipData;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.net.Uri;

import java.io.File;

/**
 * Folio's activity: the stock NativeActivity, plus what it lacks.
 *
 * Folio runs as a single task, so "Open with" while it is already running
 * arrives here instead of starting it. NativeActivity ignores that; keeping
 * the intent lets the Rust side find the document when Folio comes forward.
 *
 * It also opens the system share sheet for a PDF, and turns the screen
 * sideways for the signature pad (both called from Rust).
 */
public class FolioActivity extends NativeActivity {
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
