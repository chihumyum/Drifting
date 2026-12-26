package cc.drifting.next;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;

import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;

/**
 * The files the app hands to others, to read and nothing else.
 *
 * <p>Only what lies in {@link #folder} can be asked for, and only by an app that one such file was
 * given to: the provider is not exported, and a grant goes out with each file.
 */
public final class HandedOut extends ContentProvider {
    private static final String FOLDER = "handed-out";

    /** Where a file has to lie to be handed out. */
    static File folder(Context context) {
        return new File(context.getCacheDir(), FOLDER);
    }

    /** The address of {@code file}, which lies in {@link #folder}. */
    static Uri addressOf(Context context, File file) {
        Uri.Builder address = new Uri.Builder().scheme("content")
                .authority(context.getPackageName() + ".handed-out");
        String within = folder(context).toURI().relativize(file.toURI()).getPath();
        for (String step : within.split("/")) {
            address.appendPath(step);
        }
        return address.build();
    }

    private File fileAt(Uri address) throws FileNotFoundException {
        Context context = getContext();
        String path = address.getPath();
        if (context == null || path == null) {
            throw new FileNotFoundException();
        }
        try {
            File folder = folder(context).getCanonicalFile();
            File file = new File(folder, path).getCanonicalFile();
            if (file.getPath().startsWith(folder.getPath() + File.separator) && file.isFile()) {
                return file;
            }
        } catch (IOException e) {
            // As if it were not there.
        }
        throw new FileNotFoundException();
    }

    @Override public boolean onCreate() {
        return true;
    }

    @Override public ParcelFileDescriptor openFile(Uri address, String mode)
            throws FileNotFoundException {
        if (!"r".equals(mode)) {
            throw new FileNotFoundException("to read only");
        }
        return ParcelFileDescriptor.open(fileAt(address), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override public Cursor query(Uri address, String[] columns, String selection, String[] args,
            String order) {
        String[] asked = columns != null ? columns
                : new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        MatrixCursor answer = new MatrixCursor(asked, 1);
        try {
            File file = fileAt(address);
            MatrixCursor.RowBuilder row = answer.newRow();
            for (String column : asked) {
                if (OpenableColumns.DISPLAY_NAME.equals(column)) {
                    row.add(file.getName());
                } else if (OpenableColumns.SIZE.equals(column)) {
                    row.add(file.length());
                } else {
                    row.add(null);
                }
            }
        } catch (FileNotFoundException gone) {
            // No row: there is no such file.
        }
        return answer;
    }

    @Override public String getType(Uri address) {
        String name = address.getLastPathSegment();
        return Documents.kindOf(name == null ? "" : name);
    }

    @Override public Uri insert(Uri address, ContentValues values) {
        throw new UnsupportedOperationException();
    }

    @Override public int update(Uri address, ContentValues values, String selection,
            String[] args) {
        throw new UnsupportedOperationException();
    }

    @Override public int delete(Uri address, String selection, String[] args) {
        throw new UnsupportedOperationException();
    }
}
