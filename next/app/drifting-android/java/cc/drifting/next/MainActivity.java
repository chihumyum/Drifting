package cc.drifting.next;

import android.app.ActivityManager;
import android.app.ApplicationExitInfo;
import android.app.PendingIntent;
import android.content.ActivityNotFoundException;
import android.content.BroadcastReceiver;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.LabeledIntent;
import android.graphics.Rect;
import android.hardware.display.DisplayManager;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.util.Log;
import android.util.SparseArray;
import android.view.ActionMode;
import android.view.Display;
import android.view.View;
import android.view.Window;
import android.view.WindowInsetsController;
import android.view.WindowManager;

import dev.zed.gpui.GpuiActivity;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;

/**
 * The app's one activity: GPUI's, with what GPUI gives an app no way to ask for.
 *
 * <p>Back. The backend takes the system's Back key only for an app that has set a handler on
 * its platform window, which GPUI keeps to itself, so the key comes back here. The app is asked
 * on its own thread; when it has nothing left to close it calls {@link #leave}.
 *
 * <p>The screen's pace. The system draws an app 60 times a second unless it asks for more.
 *
 * <p>The bars' ink. The clock and the battery stand on the app's ground, light or dark.
 *
 * <p>Links ({@code drifting-next-dev:} and a sign-in's way back from the browser), the document
 * picker and the share sheet, the menu over text, the clipboard's formatting, the Keystore, and what
 * ended the app the last time. What takes long, or waits for the author, answers through a native method; the app's
 * side of each is in {@code src/activity.rs} and {@code src/files.rs}.
 */
public final class MainActivity extends GpuiActivity {
    private static final String TAG = "Drifting";
    private static final String CHOSEN = "cc.drifting.next.CHOSEN";

    /** What became of a file handed out. The app's side has the same values. */
    static final int KEPT = 0;
    static final int TAKEN = 1;
    static final int FAILED = 2;

    /**
     * How long the share sheet's word of what was chosen may come after the sheet itself has gone.
     */
    private static final long CHOICE_MS = 600;

    /** Links no one has taken yet: the first can come before the app can hear of it. */
    private final ArrayDeque<String> links = new ArrayDeque<>();

    /** What the author is asked for, by the number the app gave it. Main thread. */
    private final SparseArray<Ask> asks = new SparseArray<>();

    /** One of the system's screens over the app. */
    private static final class Ask {
        /** For the document picker: what it was asked for, and where the copies go. */
        boolean folder;
        String[] only;
        File into;
        /** For the share sheet: what the author chose in it. */
        boolean sharing;
        ComponentName chosen;
    }

    private final BroadcastReceiver choice = new BroadcastReceiver() {
        @Override public void onReceive(Context context, Intent intent) {
            Ask ask = asks.get(intent.getIntExtra(SaveActivity.ASK, 0));
            if (ask != null) {
                ask.chosen = chosenIn(intent);
            }
        }
    };

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        listenForChoices();
        Intent start = getIntent();
        // Brought back by the system, or opened again from the recent apps, it still has the link it
        // was once opened with. A new link comes by onNewIntent then.
        if (state == null
                && (start.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) == 0) {
            keepLink(start);
        }
        if (Build.VERSION.SDK_INT >= 29) {
            // No scrim of the system's under its three buttons: the app draws there.
            getWindow().setNavigationBarContrastEnforced(false);
        }
        askForTheScreensPace();
    }

    /** The most frames a second the screen has at the size it is now. */
    private void askForTheScreensPace() {
        Display screen = getSystemService(DisplayManager.class).getDisplay(Display.DEFAULT_DISPLAY);
        if (screen == null) {
            return;
        }
        Display.Mode now = screen.getMode();
        float most = now.getRefreshRate();
        for (Display.Mode mode : screen.getSupportedModes()) {
            if (mode.getPhysicalWidth() == now.getPhysicalWidth()
                    && mode.getPhysicalHeight() == now.getPhysicalHeight()) {
                most = Math.max(most, mode.getRefreshRate());
            }
        }
        WindowManager.LayoutParams window = getWindow().getAttributes();
        window.preferredRefreshRate = most;
        getWindow().setAttributes(window);
    }

    @SuppressWarnings("deprecation")
    @Override public void onBackPressed() {
        try {
            nativeBack();
        } catch (UnsatisfiedLinkError notYet) {
            // The app is still starting: it has nothing to close.
            leave();
        }
    }

    /**
     * Puts the app away as the Home gesture does. It is not finished: starting again would run
     * the app a second time in one process.
     */
    public void leave() {
        runOnUiThread(() -> moveTaskToBack(true));
    }

    /**
     * Says which ground the app draws: the status and navigation bars are written in light ink on a
     * dark one, or in dark ink, and what the system draws over the app (the menu over text) is dark
     * or light with it.
     */
    public void setGroundDark(boolean dark) {
        runOnUiThread(() -> {
            setTheme(dark ? android.R.style.Theme_DeviceDefault_NoActionBar
                    : android.R.style.Theme_DeviceDefault_Light_NoActionBar);
            writeBars(dark);
        });
    }

    @SuppressWarnings("deprecation")
    private void writeBars(boolean dark) {
        Window window = getWindow();
        if (Build.VERSION.SDK_INT >= 30) {
            WindowInsetsController bars = window.getInsetsController();
            if (bars != null) {
                int ink = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                        | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                bars.setSystemBarsAppearance(dark ? 0 : ink, ink);
            }
            return;
        }
        View decor = window.getDecorView();
        int ink = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
        int flags = decor.getSystemUiVisibility();
        decor.setSystemUiVisibility(dark ? flags & ~ink : flags | ink);
    }

    // Links.

    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        keepLink(intent);
        tellLinks();
    }

    private void keepLink(Intent intent) {
        if (Intent.ACTION_VIEW.equals(intent.getAction()) && intent.getDataString() != null) {
            links.add(intent.getDataString());
        }
    }

    /** The app can hear of links now. */
    public void sendLinks() {
        runOnUiThread(this::tellLinks);
    }

    private void tellLinks() {
        try {
            while (!links.isEmpty()) {
                nativeLink(links.peek());
                links.remove();
            }
        } catch (UnsatisfiedLinkError notYet) {
            // They wait for sendLinks.
        }
    }

    // The network.

    /**
     * Tells the app of each network the system comes to use, the one there is now first. For as long
     * as the process lasts, which is as long as this activity.
     */
    public void followNetworks() {
        try {
            getSystemService(ConnectivityManager.class).registerDefaultNetworkCallback(
                    new ConnectivityManager.NetworkCallback() {
                        @Override public void onAvailable(Network network) {
                            nativeNetwork();
                        }
                    });
        } catch (RuntimeException e) {
            Log.w(TAG, "the system will not say when there is a network", e);
        }
    }

    // Files.

    /**
     * Asks the author for files of these kinds (any, when there are none), or for a folder, and
     * copies them into {@code into}; {@link #nativePicked} hears of it once.
     */
    public void pick(int number, boolean folder, boolean multiple, String[] kinds, String[] only,
            String into) {
        runOnUiThread(() -> {
            Ask ask = new Ask();
            ask.folder = folder;
            ask.only = only;
            ask.into = new File(into);
            asks.put(number, ask);
            try {
                startActivityForResult(Documents.picker(folder, multiple, kinds), number);
            } catch (ActivityNotFoundException e) {
                Log.w(TAG, "the system has no document picker");
                asks.remove(number);
                nativePicked(number, new String[0], new String[0]);
            }
        });
    }

    /**
     * Offers {@code file}, which lies in {@link HandedOut}'s folder, to the other apps: to send, with
     * {@code save} as the app's own entry beside them, or without it to open. {@link
     * #nativeHandedOut} hears once what became of it.
     */
    public void handOut(int number, String file, String save) {
        runOnUiThread(() -> {
            File lies = new File(file);
            Uri address = HandedOut.addressOf(this, lies);
            String kind = Documents.kindOf(lies.getName());
            Intent offer;
            if (save == null) {
                offer = new Intent(Intent.ACTION_VIEW).setDataAndType(address, kind);
            } else {
                offer = new Intent(Intent.ACTION_SEND).setType(kind)
                        .putExtra(Intent.EXTRA_STREAM, address);
                // The sheet itself reads the file from here, to show it.
                offer.setClipData(ClipData.newRawUri("", address));
            }
            offer.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            Intent told = new Intent(CHOSEN).setPackage(getPackageName())
                    .putExtra(SaveActivity.ASK, number);
            int flags = PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_ONE_SHOT;
            if (Build.VERSION.SDK_INT >= 31) {
                // The system writes what was chosen into it.
                flags |= PendingIntent.FLAG_MUTABLE;
            }
            Intent sheet = Intent.createChooser(offer, null,
                    PendingIntent.getBroadcast(this, number, told, flags).getIntentSender());
            if (save != null) {
                Intent keep = new Intent(this, SaveActivity.class)
                        .setAction(Intent.ACTION_CREATE_DOCUMENT)
                        .putExtra(SaveActivity.FILE, file).putExtra(SaveActivity.ASK, number);
                sheet.putExtra(Intent.EXTRA_INITIAL_INTENTS, new Intent[] {
                    new LabeledIntent(keep, getPackageName(), save, 0)
                });
            }
            Ask ask = new Ask();
            ask.sharing = true;
            asks.put(number, ask);
            handing = this;
            startActivityForResult(sheet, number);
        });
    }

    /** The activity whose file {@link SaveActivity} saves. Main thread. */
    private static MainActivity handing;

    @Override protected void onActivityResult(int number, int result, Intent answer) {
        Ask ask = asks.get(number);
        if (ask == null) {
            super.onActivityResult(number, result, answer);
            return;
        }
        if (ask.sharing) {
            getWindow().getDecorView().postDelayed(() -> sheetGone(number, ask), CHOICE_MS);
            return;
        }
        asks.remove(number);
        List<Uri> picked = Documents.picked(result == RESULT_OK ? answer : null);
        new Thread(() -> {
            List<String> copies = new ArrayList<>();
            List<String> leftOut = new ArrayList<>();
            Documents.copy(getContentResolver(), picked, ask.folder, ask.only, ask.into, copies,
                    leftOut);
            nativePicked(number, copies.toArray(new String[0]), leftOut.toArray(new String[0]));
        }, "copy what was picked").start();
    }

    /** The share sheet has closed. When the app's own entry was chosen, that answers instead. */
    private void sheetGone(int number, Ask ask) {
        ComponentName ours = new ComponentName(this, SaveActivity.class);
        if (asks.get(number) == ask && !ours.equals(ask.chosen)) {
            handedOut(number, ask.chosen == null ? KEPT : TAKEN);
        }
    }

    private void handedOut(int number, int how) {
        if (asks.get(number) != null) {
            asks.remove(number);
            nativeHandedOut(number, how);
        }
    }

    /** {@link SaveActivity} is done. Main thread. */
    static void saved(int number, int how) {
        if (handing != null) {
            handing.handedOut(number, how);
        }
    }

    private void listenForChoices() {
        IntentFilter chosen = new IntentFilter(CHOSEN);
        if (Build.VERSION.SDK_INT >= 33) {
            registerReceiver(choice, chosen, Context.RECEIVER_NOT_EXPORTED);
        } else {
            registerBefore33(chosen);
        }
    }

    /** Any app could send it there: it says only that something was chosen, and is asked for no more. */
    @android.annotation.SuppressLint("UnspecifiedRegisterReceiverFlag")
    private void registerBefore33(IntentFilter chosen) {
        registerReceiver(choice, chosen);
    }

    @SuppressWarnings("deprecation")
    private static ComponentName chosenIn(Intent intent) {
        return Build.VERSION.SDK_INT >= 33
                ? intent.getParcelableExtra(Intent.EXTRA_CHOSEN_COMPONENT, ComponentName.class)
                : (ComponentName) intent.getParcelableExtra(Intent.EXTRA_CHOSEN_COMPONENT);
    }

    @Override protected void onDestroy() {
        unregisterReceiver(choice);
        if (handing == this) {
            handing = null;
        }
        super.onDestroy();
    }

    // The menu over text.

    /** The one that is up, if any. Main thread. */
    private ActionMode textMenu;

    /**
     * Shows the system's toolbar over the words at these pixels, in place of the one before. {@link
     * #nativeTextMenu} hears once what became of it. See {@link TextMenu}. Any thread.
     */
    public void showTextMenu(int number, int[] items, String[] words, int left, int top, int right,
            int bottom) {
        runOnUiThread(() -> {
            putTextMenuAway();
            // Whether there is something, not what: the system tells the author when an app reads it.
            boolean paste = getSystemService(ClipboardManager.class).hasPrimaryClip();
            TextMenu menu = new TextMenu(items, words, paste, new Rect(left, top, right, bottom),
                    item -> nativeTextMenu(number, item));
            textMenu = getWindow().getDecorView().startActionMode(menu, ActionMode.TYPE_FLOATING);
            if (textMenu == null) {
                menu.answer(-1);
            }
        });
    }

    /** Any thread. */
    public void hideTextMenu() {
        runOnUiThread(this::putTextMenuAway);
    }

    private void putTextMenuAway() {
        if (textMenu != null) {
            textMenu.finish();
            textMenu = null;
        }
    }

    // The clipboard's formatting. Any thread.

    /** The HTML another app copied with its text, or null. */
    public String clipboardHtml() {
        ClipData clip = getSystemService(ClipboardManager.class).getPrimaryClip();
        return clip == null || clip.getItemCount() == 0 ? null : clip.getItemAt(0).getHtmlText();
    }

    /** Puts {@code html} beside the plain text that is on the clipboard already. */
    public void addClipboardHtml(String html) {
        ClipboardManager clipboard = getSystemService(ClipboardManager.class);
        ClipData clip = clipboard.getPrimaryClip();
        CharSequence text =
                clip == null || clip.getItemCount() == 0 ? null : clip.getItemAt(0).getText();
        if (text != null) {
            clipboard.setPrimaryClip(ClipData.newHtmlText("", text, html));
        }
    }

    // The Keystore. Any thread.

    public byte[] seal(byte[] plain, String owner) throws GeneralSecurityException, IOException {
        return Vault.seal(plain, owner.getBytes(StandardCharsets.UTF_8));
    }

    public byte[] unseal(byte[] sealed, String owner)
            throws GeneralSecurityException, IOException {
        return Vault.unseal(sealed, owner.getBytes(StandardCharsets.UTF_8));
    }

    /** See {@link Pictures#decode}. Any thread. */
    public Object[] decodePicture(byte[] picture, int side) throws IOException {
        return Pictures.decode(picture, side);
    }

    // What ended the app. Any thread.

    /**
     * The crashes the system saw since {@code after} (milliseconds since 1970), newest first. Each is
     * {@code {long[] {when, reason, status}, String description, byte[] trace}}, the last two of them
     * null when there is none. Android 11 and later; before, none.
     */
    public Object[] crashesSince(long after) {
        List<Object[]> crashes = new ArrayList<>();
        if (Build.VERSION.SDK_INT < 30) {
            return crashes.toArray();
        }
        ActivityManager system = getSystemService(ActivityManager.class);
        for (ApplicationExitInfo exit : system.getHistoricalProcessExitReasons(null, 0, 0)) {
            int reason = exit.getReason();
            boolean crashed = reason == ApplicationExitInfo.REASON_CRASH
                    || reason == ApplicationExitInfo.REASON_CRASH_NATIVE
                    || reason == ApplicationExitInfo.REASON_ANR;
            if (crashed && exit.getTimestamp() > after) {
                crashes.add(new Object[] {
                    new long[] {exit.getTimestamp(), reason, exit.getStatus()},
                    exit.getDescription(), traceOf(exit)
                });
            }
        }
        return crashes.toArray();
    }

    private static byte[] traceOf(ApplicationExitInfo exit) {
        if (Build.VERSION.SDK_INT < 31
                || exit.getReason() != ApplicationExitInfo.REASON_CRASH_NATIVE) {
            return null;
        }
        try (InputStream in = exit.getTraceInputStream()) {
            if (in == null) {
                return null;
            }
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            Documents.pour(in, out);
            return out.toByteArray();
        } catch (IOException e) {
            return null;
        }
    }

    // The app's side.

    /** Back was pressed; the app answers on its own thread. */
    private static native void nativeBack();

    private static native void nativeLink(String link);

    private static native void nativeNetwork();

    private static native void nativePicked(int number, String[] copies, String[] leftOut);

    private static native void nativeHandedOut(int number, int how);

    private static native void nativeTextMenu(int number, int item);
}
