package cc.drifting.next;

import android.content.ClipData;
import android.content.ContentResolver;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.provider.DocumentsContract;
import android.provider.DocumentsContract.Document;
import android.provider.OpenableColumns;
import android.util.Log;
import android.webkit.MimeTypeMap;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * What the author picks in the system's document picker, copied into a folder of ours.
 *
 * <p>What is picked belongs to another app, which hands out its bytes and no path. No permission is
 * asked for: the author's choice is the permission, and nothing here writes to what was picked.
 */
final class Documents {
    private static final String TAG = "Drifting";
    private static final int BUFFER = 64 * 1024;

    private Documents() {}

    /** The system's picker for files (of these kinds, or any), or for one folder. */
    static Intent picker(boolean folder, boolean multiple, String[] kinds) {
        if (folder) {
            return new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
        }
        Intent picker = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType("*/*")
                .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, multiple);
        if (kinds.length > 0) {
            picker.putExtra(Intent.EXTRA_MIME_TYPES, kinds);
        }
        return picker;
    }

    /** What the picker answered with; empty for a cancel. */
    static List<Uri> picked(Intent answer) {
        List<Uri> picked = new ArrayList<>();
        if (answer == null) {
            return picked;
        }
        ClipData several = answer.getClipData();
        if (several == null) {
            if (answer.getData() != null) {
                picked.add(answer.getData());
            }
            return picked;
        }
        for (int i = 0; i < several.getItemCount(); i++) {
            Uri uri = several.getItemAt(i).getUri();
            if (uri != null) {
                picked.add(uri);
            }
        }
        return picked;
    }

    /**
     * Copies {@code picked} into {@code into}, each in a folder of its own (two can have one name),
     * and adds the copies to {@code copies} and the names of what could not be read to {@code
     * leftOut}. Of a folder, with {@code only} not empty, just the files with these extensions, and
     * nothing hidden. Can take long: what is only in the cloud is fetched first.
     */
    static void copy(ContentResolver from, List<Uri> picked, boolean folder, String[] only,
            File into, List<String> copies, List<String> leftOut) {
        for (int n = 0; n < picked.size(); n++) {
            Uri uri = picked.get(n);
            String name = "";
            try {
                File place = new File(into, Integer.toString(n));
                makeFolder(place);
                if (folder) {
                    String root = DocumentsContract.getTreeDocumentId(uri);
                    name = nameOf(from, DocumentsContract.buildDocumentUriUsingTree(uri, root));
                    File copy = new File(place, plain(name));
                    copyFolder(from, uri, root, only, copy);
                    copies.add(copy.getPath());
                } else {
                    name = nameOf(from, uri);
                    File copy = new File(place, withExtension(plain(name), from.getType(uri)));
                    copyFile(from, uri, copy);
                    copies.add(copy.getPath());
                }
            } catch (IOException | RuntimeException e) {
                // Another app's provider can throw anything at all.
                Log.w(TAG, "a picked file could not be read: " + e.getClass().getSimpleName());
                leftOut.add(name);
            }
        }
    }

    private static void copyFolder(ContentResolver from, Uri tree, String folder, String[] only,
            File to) throws IOException {
        makeFolder(to);
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, folder);
        String[] columns = {
            Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE
        };
        List<String[]> found = new ArrayList<>();
        try (Cursor c = from.query(children, columns, null, null, null)) {
            if (c == null) {
                throw new IOException("the folder has no list");
            }
            while (c.moveToNext()) {
                found.add(new String[] {c.getString(0), c.getString(1), c.getString(2)});
            }
        }
        for (String[] child : found) {
            String name = plain(child[1]);
            if (only.length > 0 && name.startsWith(".")) {
                continue;
            }
            if (Document.MIME_TYPE_DIR.equals(child[2])) {
                copyFolder(from, tree, child[0], only, new File(to, name));
            } else if (only.length == 0 || isOneOf(name, only)) {
                Uri file = DocumentsContract.buildDocumentUriUsingTree(tree, child[0]);
                copyFile(from, file, new File(to, name));
            }
        }
    }

    private static void copyFile(ContentResolver from, Uri uri, File to) throws IOException {
        try (InputStream in = from.openInputStream(uri);
                OutputStream out = new FileOutputStream(to)) {
            if (in == null) {
                throw new IOException("the file has no content");
            }
            pour(in, out);
        }
    }

    static void pour(InputStream in, OutputStream out) throws IOException {
        byte[] buffer = new byte[BUFFER];
        for (int n = in.read(buffer); n >= 0; n = in.read(buffer)) {
            out.write(buffer, 0, n);
        }
    }

    /** Its name as the other app shows it. */
    private static String nameOf(ContentResolver from, Uri uri) {
        try (Cursor c = from.query(uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null,
                null)) {
            String name = c != null && c.moveToFirst() ? c.getString(0) : null;
            return name == null ? "" : name;
        }
    }

    /** {@code name} as one step of a path. */
    private static String plain(String name) {
        String plain = name == null ? "" : name.replace('/', '_').replace('\0', '_').trim();
        return plain.isEmpty() || plain.equals(".") || plain.equals("..") ? "file" : plain;
    }

    /** With the extension its kind has, when the other app names it without one. */
    private static String withExtension(String name, String kind) {
        String extension =
                kind == null ? null : MimeTypeMap.getSingleton().getExtensionFromMimeType(kind);
        return name.lastIndexOf('.') > 0 || extension == null ? name : name + "." + extension;
    }

    private static boolean isOneOf(String name, String[] extensions) {
        String lower = name.toLowerCase(Locale.ROOT);
        for (String extension : extensions) {
            if (lower.endsWith("." + extension.toLowerCase(Locale.ROOT))) {
                return true;
            }
        }
        return false;
    }

    private static void makeFolder(File folder) throws IOException {
        if (!folder.isDirectory() && !folder.mkdirs()) {
            throw new IOException("a folder could not be made");
        }
    }

    /** The kind of a file of ours, for the apps it is offered to. */
    static String kindOf(String name) {
        int dot = name.lastIndexOf('.');
        String extension = dot < 0 ? "" : name.substring(dot + 1).toLowerCase(Locale.ROOT);
        String kind = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension);
        return kind == null ? "application/octet-stream" : kind;
    }
}
