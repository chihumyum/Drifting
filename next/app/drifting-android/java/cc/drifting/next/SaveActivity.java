package cc.drifting.next;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.provider.DocumentsContract;
import android.util.Log;

import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * "Save to a file", the app's own entry in the system's share sheet: Android's has none.
 *
 * <p>It shows nothing itself. The system asks where the file goes, and it is copied there.
 */
public final class SaveActivity extends Activity {
    static final String FILE = "cc.drifting.next.FILE";
    static final String ASK = "cc.drifting.next.ASK";
    private static final int WHERE = 1;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        if (state != null) {
            // The system's screen is still up, and answers the new one of these.
            return;
        }
        String file = getIntent().getStringExtra(FILE);
        if (file == null) {
            finish();
            return;
        }
        String name = new File(file).getName();
        Intent where = new Intent(Intent.ACTION_CREATE_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType(Documents.kindOf(name))
                .putExtra(Intent.EXTRA_TITLE, name);
        try {
            startActivityForResult(where, WHERE);
        } catch (ActivityNotFoundException e) {
            leave(MainActivity.FAILED);
        }
    }

    @Override protected void onActivityResult(int request, int result, Intent answer) {
        Uri to = result == RESULT_OK && answer != null ? answer.getData() : null;
        if (to == null) {
            leave(MainActivity.KEPT);
            return;
        }
        File file = new File(getIntent().getStringExtra(FILE));
        new Thread(() -> {
            int how = write(file, to) ? MainActivity.TAKEN : MainActivity.FAILED;
            runOnUiThread(() -> leave(how));
        }, "save a file").start();
    }

    private boolean write(File file, Uri to) {
        try (InputStream in = new FileInputStream(file);
                OutputStream out = getContentResolver().openOutputStream(to, "wt")) {
            if (out == null) {
                throw new IOException("the place takes no file");
            }
            Documents.pour(in, out);
            return true;
        } catch (IOException | RuntimeException e) {
            Log.w("Drifting", "a file could not be saved: " + e.getClass().getSimpleName());
        }
        try {
            // Half a file is no file.
            DocumentsContract.deleteDocument(getContentResolver(), to);
        } catch (IOException | RuntimeException e) {
            Log.w("Drifting", "nor removed: " + e.getClass().getSimpleName());
        }
        return false;
    }

    private void leave(int how) {
        MainActivity.saved(getIntent().getIntExtra(ASK, 0), how);
        finish();
    }
}
