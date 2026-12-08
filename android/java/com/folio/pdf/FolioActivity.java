package com.folio.pdf;

import android.app.NativeActivity;
import android.content.Intent;

/**
 * Folio's activity: the stock NativeActivity, plus one thing it lacks.
 *
 * Folio runs as a single task, so "Open with" while it is already running
 * arrives here instead of starting it. NativeActivity ignores that; keeping
 * the intent lets the Rust side find the document when Folio comes forward.
 */
public class FolioActivity extends NativeActivity {
    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
    }
}
