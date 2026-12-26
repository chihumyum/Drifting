package cc.drifting.next;

import android.hardware.display.DisplayManager;
import android.os.Build;
import android.os.Bundle;
import android.view.Display;
import android.view.View;
import android.view.Window;
import android.view.WindowInsetsController;
import android.view.WindowManager;

import dev.zed.gpui.GpuiActivity;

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
 */
public final class MainActivity extends GpuiActivity {
    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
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

    /** Writes the status and navigation bars in light ink on a dark ground, or in dark ink. */
    public void setGroundDark(boolean dark) {
        runOnUiThread(() -> writeBars(dark));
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

    /** Back was pressed; the app answers on its own thread. */
    private static native void nativeBack();
}
