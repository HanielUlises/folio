package com.folio.pdf;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;

import java.io.File;
import java.io.FileNotFoundException;

/**
 * Hands a document (PDF, EPUB or DjVu) to the app it is shared with.
 *
 * Other apps can't read Folio's files directly, so a shared document goes
 * out as a content:// address served from here. The provider isn't exported:
 * an app can read only the one address Folio's share granted it, and only
 * documents, read-only.
 */
public class ShareProvider extends ContentProvider {
    static final String AUTHORITY = "com.folio.pdf.share";

    /** The address for a file, shown to the other app under `name`. */
    static Uri uriFor(File file, String name) {
        return new Uri.Builder()
                .scheme("content")
                .authority(AUTHORITY)
                .path(file.getAbsolutePath())
                .appendQueryParameter("name", name)
                .build();
    }

    /** The MIME type of a document Folio reads, from its name; null for others. */
    static String typeOf(String name) {
        String n = name == null ? "" : name.toLowerCase();
        if (n.endsWith(".pdf")) {
            return "application/pdf";
        } else if (n.endsWith(".epub")) {
            return "application/epub+zip";
        } else if (n.endsWith(".djvu") || n.endsWith(".djv")) {
            return "image/vnd.djvu";
        }
        return null;
    }

    private static File fileOf(Uri uri) throws FileNotFoundException {
        String path = uri.getPath();
        if (path == null || typeOf(path) == null) {
            throw new FileNotFoundException("not a document");
        }
        return new File(path);
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public String getType(Uri uri) {
        String t = typeOf(uri.getPath());
        return t != null ? t : "application/pdf";
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!"r".equals(mode)) {
            throw new FileNotFoundException("read-only");
        }
        return ParcelFileDescriptor.open(fileOf(uri), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public Cursor query(Uri uri, String[] projection, String selection, String[] args, String order) {
        File file;
        try {
            file = fileOf(uri);
        } catch (FileNotFoundException e) {
            return null;
        }
        String name = uri.getQueryParameter("name");
        if (name == null || name.isEmpty()) {
            name = file.getName();
        }
        String[] cols = projection != null ? projection : new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        Object[] row = new Object[cols.length];
        for (int i = 0; i < cols.length; i++) {
            if (OpenableColumns.DISPLAY_NAME.equals(cols[i])) {
                row[i] = name;
            } else if (OpenableColumns.SIZE.equals(cols[i])) {
                row[i] = file.length();
            }
        }
        MatrixCursor c = new MatrixCursor(cols, 1);
        c.addRow(row);
        return c;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int delete(Uri uri, String selection, String[] args) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int update(Uri uri, ContentValues values, String selection, String[] args) {
        throw new UnsupportedOperationException();
    }
}
