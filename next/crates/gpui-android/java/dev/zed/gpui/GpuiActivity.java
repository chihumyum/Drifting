package dev.zed.gpui;

import android.app.NativeActivity;
import android.graphics.Insets;
import android.os.Build;
import android.os.Bundle;
import android.os.IBinder;
import android.text.Editable;
import android.text.InputType;
import android.text.Selection;
import android.text.SpannableStringBuilder;
import android.view.KeyEvent;
import android.view.RoundedCorner;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;
import android.view.WindowManager;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.CorrectionInfo;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.ExtractedText;
import android.view.inputmethod.ExtractedTextRequest;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

import java.util.List;

/**
 * The activity of a GPUI app that needs the window's insets or the soft keyboard.
 *
 * <p>An app names this class as its activity in the manifest, or subclasses it. When
 * the native platform starts, it registers the natives below on this class, or on the
 * nearest superclass that declares them, so a subclass needs no declarations of its own.
 * NativeActivity loads the app's library from {@code android.app.lib_name}; this class
 * does not load it. With a plain NativeActivity the app runs, but gets no insets and no
 * keyboard.
 *
 * <p>The insets go to the native side in physical pixels: the safe area (system bars and
 * display cutouts), the keyboard, and on API 31 and later the rounded corner radii. The
 * native side asks for the keyboard to be shown or hidden.
 *
 * <p>The keyboard edits a mirror of the focused GPUI field: the text around its selection,
 * which the native side pushes after every change. Each edit the keyboard makes goes to the
 * native side as one call, and the mirror takes the state the native side answers with. The
 * native side owns the text.
 *
 * <p>On API 30 and later the window is edge to edge, so the keyboard does not resize it
 * and the keyboard is an inset. On API 26 to 29 the window keeps the default: adjustResize
 * resizes it when the keyboard shows, so the keyboard inset stays 0, and the safe area is
 * the window's system window insets, which are 0 because the window is laid out between
 * the bars.
 *
 * <p>Adapted from gpui-mobile, used under its Apache-2.0 license option.
 */
public class GpuiActivity extends NativeActivity {
    /** The delay between the window gaining focus and a wanted keyboard showing, so the window settles. */
    private static final long SHOW_AFTER_FOCUS_MS = 60;

    /** The delay before the watch for a closed keyboard starts, and between its checks. */
    private static final long IME_WATCH_START_MS = 300;
    private static final long IME_WATCH_MS = 200;
    /** How many checks the watch makes for a keyboard that never comes up. */
    private static final int IME_WATCH_TICKS = 15;

    /**
     * The alpha of the input proxy. Not 0, which would hide the view from the autofill
     * service that a later change may use.
     */
    private static final float PROXY_ALPHA = 0.01f;

    /** The edit kinds that {@link #nativeInputEdit} takes. The native side has the same values. */
    private static final int KIND_COMMIT = 0;
    private static final int KIND_COMPOSE = 1;
    private static final int KIND_FINISH_COMPOSING = 2;
    private static final int KIND_SET_COMPOSING_REGION = 3;
    private static final int KIND_SET_SELECTION = 4;
    private static final int KIND_DELETE_SURROUNDING = 5;
    private static final int KIND_DELETE_SURROUNDING_CODE_POINTS = 6;
    private static final int KIND_BACKSPACE = 7;
    private static final int KIND_ENTER = 8;
    private static final int KIND_REPLACE = 9;

    /** The view the keyboard connects to, created in onCreate. */
    private InputProxy inputProxy;

    /**
     * Whether the app wants the keyboard. {@link #showSoftKeyboard} sets it and
     * {@link #hideSoftKeyboard} clears it, and the watch clears it when the system closes the keyboard.
     */
    private boolean keyboardWanted;

    /** Whether the system is moving the keyboard, from onPrepare to onEnd. */
    private boolean keyboardMoves;

    /** Whether the watch has seen the keyboard up, and how many checks it has made while waiting for it. */
    private boolean imeSeen;
    private int imeWatchTicks;

    /** Shows the keyboard after the window's focus comes, if it is still wanted. */
    private final Runnable showWhenFocused = () -> {
        if (keyboardWanted) showKeyboardNow();
    };

    /**
     * Notices when the system closes the keyboard without GPUI asking. On Android 13 and later
     * the system closes it on back without any key event reaching the proxy, so the field keeps
     * the focus with no keyboard. The keyboard then stays closed, also when the window regains
     * the focus, until the app asks for it again.
     */
    private final Runnable imeWatch = new Runnable() {
        @Override public void run() {
            if (!keyboardWanted || !inputProxy.hasFocus()) return;
            if (imeVisible()) {
                imeSeen = true;
            } else if (imeSeen) {
                imeSeen = false;
                keyboardWanted = false;
                return;
            } else if (++imeWatchTicks > IME_WATCH_TICKS) {
                return;
            }
            inputProxy.postDelayed(this, IME_WATCH_MS);
        }
    };

    // setDecorFitsSystemWindows is deprecated in the API 35 SDK, where Android 15 enforces
    // edge to edge for apps targeting 35. It still decides the layout on API 30 to 34.
    @SuppressWarnings("deprecation")
    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        if (Build.VERSION.SDK_INT >= 30) getWindow().setDecorFitsSystemWindows(false);
        // Outside touch mode the system gives the proxy, the one view that takes the focus, the
        // focus as the window opens, and would show the keyboard for it: nothing has asked yet.
        getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_HIDDEN
                | WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE);
        inputProxy = new InputProxy();
        inputProxy.setAlpha(PROXY_ALPHA);
        addContentView(inputProxy, new ViewGroup.LayoutParams(1, 1));
        View decor = getWindow().getDecorView();
        decor.setOnApplyWindowInsetsListener((view, insets) -> {
            // Before the keyboard moves the system applies where it will end, once. Passed on,
            // that shows for a frame, ahead of the first step of the way there.
            if (!keyboardMoves) reportInsets(insets);
            return view.onApplyWindowInsets(insets);
        });
        if (Build.VERSION.SDK_INT >= 30) setInsetsAnimationCallback(decor);
    }

    @Override public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        // The IME ignores a request made before the window has focus, so a wanted keyboard
        // is shown once the focus comes back.
        if (hasFocus && keyboardWanted) inputProxy.postDelayed(showWhenFocused, SHOW_AFTER_FOCUS_MS);
    }

    /** Reports the insets while the keyboard animates. API 30 and later. */
    private void setInsetsAnimationCallback(View decor) {
        decor.setWindowInsetsAnimationCallback(new WindowInsetsAnimation.Callback(
                WindowInsetsAnimation.Callback.DISPATCH_MODE_STOP) {
            @Override public void onPrepare(WindowInsetsAnimation animation) {
                if ((animation.getTypeMask() & WindowInsets.Type.ime()) != 0) keyboardMoves = true;
            }

            @Override public WindowInsets onProgress(WindowInsets insets,
                    List<WindowInsetsAnimation> runningAnimations) {
                reportInsets(insets);
                return insets;
            }

            @Override public void onEnd(WindowInsetsAnimation animation) {
                if ((animation.getTypeMask() & WindowInsets.Type.ime()) != 0) keyboardMoves = false;
                // The values at rest are exact, so the animation's end reports them again.
                reportInsets(getWindow().getDecorView().getRootWindowInsets());
            }
        });
    }

    /**
     * Reports the current insets. The native side calls this once it has registered its
     * methods, since the insets may have been reported before that. Any thread.
     */
    public void refreshInsets() {
        runOnUiThread(() -> reportInsets(getWindow().getDecorView().getRootWindowInsets()));
    }

    /**
     * Shows the soft keyboard for the focused field. Any thread. If the window has no focus
     * yet, the keyboard is shown when it gets the focus.
     */
    public void showSoftKeyboard() {
        runOnUiThread(() -> {
            keyboardWanted = true;
            if (getWindow().getDecorView().hasWindowFocus()) showKeyboardNow();
        });
    }

    /** Hides the soft keyboard. Any thread. */
    public void hideSoftKeyboard() {
        runOnUiThread(() -> {
            keyboardWanted = false;
            inputProxy.removeCallbacks(showWhenFocused);
            inputProxy.removeCallbacks(imeWatch);
            IBinder token = inputProxy.getWindowToken();
            InputMethodManager imm = getSystemService(InputMethodManager.class);
            if (imm != null && token != null) imm.hideSoftInputFromWindow(token, 0);
            inputProxy.clearFocus();
        });
    }

    /**
     * Takes the focused field's state from the native side: its text around the selection and
     * the selection and composing range in that text, and the keyboard's configuration. Any
     * thread. See {@link InputProxy#applyState}.
     */
    public void gpuiInputState(long session, long seq, String text, int[] state) {
        runOnUiThread(() -> inputProxy.applyState(session, seq, text, state));
    }

    /** Gives the proxy the focus and asks the IME to show. UI thread, with the window focused. */
    private void showKeyboardNow() {
        inputProxy.requestFocus();
        InputMethodManager imm = getSystemService(InputMethodManager.class);
        if (imm == null) return;
        imm.restartInput(inputProxy);
        imm.showSoftInput(inputProxy, InputMethodManager.SHOW_IMPLICIT);
        imeSeen = false;
        imeWatchTicks = 0;
        inputProxy.removeCallbacks(imeWatch);
        inputProxy.postDelayed(imeWatch, IME_WATCH_START_MS);
    }

    /** Whether the soft keyboard is up. Read from the root window's insets. */
    @SuppressWarnings("deprecation")
    private boolean imeVisible() {
        WindowInsets insets = getWindow().getDecorView().getRootWindowInsets();
        if (insets == null) return false;
        if (Build.VERSION.SDK_INT >= 30) return insets.isVisible(WindowInsets.Type.ime());
        return insets.getSystemWindowInsetBottom() > insets.getStableInsetBottom();
    }

    /**
     * Sends the insets to the native side: the safe area as left, top, right and bottom, the
     * keyboard in the same order, then the corner radii as top-left, top-right, bottom-right
     * and bottom-left. Values are physical pixels. Rust reads them in this order.
     */
    @SuppressWarnings("deprecation")
    private void reportInsets(WindowInsets insets) {
        if (insets == null) return;
        int[] values = new int[12];
        if (Build.VERSION.SDK_INT >= 30) {
            putInsets(values, 0, insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout()));
            putInsets(values, 4, insets.getInsets(WindowInsets.Type.ime()));
        } else {
            // The keyboard resizes the window on these versions, so it is not an inset.
            values[0] = insets.getSystemWindowInsetLeft();
            values[1] = insets.getSystemWindowInsetTop();
            values[2] = insets.getSystemWindowInsetRight();
            values[3] = insets.getSystemWindowInsetBottom();
        }
        if (Build.VERSION.SDK_INT >= 31) {
            values[8] = cornerRadius(insets, RoundedCorner.POSITION_TOP_LEFT);
            values[9] = cornerRadius(insets, RoundedCorner.POSITION_TOP_RIGHT);
            values[10] = cornerRadius(insets, RoundedCorner.POSITION_BOTTOM_RIGHT);
            values[11] = cornerRadius(insets, RoundedCorner.POSITION_BOTTOM_LEFT);
        }
        pushInsets(values);
    }

    private static void putInsets(int[] values, int start, Insets insets) {
        values[start] = insets.left;
        values[start + 1] = insets.top;
        values[start + 2] = insets.right;
        values[start + 3] = insets.bottom;
    }

    /** The radius of one corner, or 0 where the display's corner is square or unknown. API 31 and later. */
    private static int cornerRadius(WindowInsets insets, int position) {
        RoundedCorner corner = insets.getRoundedCorner(position);
        return corner == null ? 0 : corner.getRadius();
    }

    /**
     * Calls the native side. The natives are registered on the app's own thread after
     * NativeActivity has loaded the library, so an early report throws UnsatisfiedLinkError.
     * The native side asks for the insets again once it has registered them (refreshInsets),
     * so the early value is not needed.
     */
    private void pushInsets(int[] values) {
        try {
            nativeInsets(values);
        } catch (UnsatisfiedLinkError notRegisteredYet) {
            // Dropped: refreshInsets reports the current insets after the registration.
        }
    }

    /** The value of {@code value} within {@code low} and {@code high}. */
    private static int clamp(int value, int low, int high) {
        return Math.max(low, Math.min(high, value));
    }

    /** The caret offset after {@code length} characters were committed with the keyboard's {@code newCursorPosition}. */
    private static int caretAfter(int length, int newCursorPosition) {
        return newCursorPosition > 0 ? (int) Math.min(length, (long) length + newCursorPosition - 1) : 0;
    }

    /**
     * The offset that moves {@code count} code points from {@code index}: forward when
     * {@code count} is positive, back when it is negative, and stopping at either end of the text.
     */
    private static int codePointOffset(CharSequence text, int index, int count) {
        int offset = index;
        if (count >= 0) {
            for (int n = 0; n < count && offset < text.length(); n++) {
                offset += Character.charCount(Character.codePointAt(text, offset));
            }
        } else {
            for (int n = 0; n < -count && offset > 0; n++) {
                offset -= Character.charCount(Character.codePointBefore(text, offset));
            }
        }
        return offset;
    }

    /**
     * The view the soft keyboard connects to. It draws nothing and takes no text of its own:
     * it holds the mirror of the focused GPUI field, which the keyboard reads through
     * {@link GpuiInputConnection}.
     */
    private final class InputProxy extends View {
        /** The focused field's text around its selection, as the keyboard reads and edits it. */
        private final SpannableStringBuilder mirror = new SpannableStringBuilder();
        /** The document offset of the mirror's first character. Rust's offsets are document offsets. */
        private int base;
        /** The session of the field the mirror shows. A connection of another session refuses edits. */
        private long session;
        /** The sequence number of the last edit sent to the native side. */
        private long sentSeq;
        /** The composing range in mirror offsets, or -1 when nothing composes. */
        private int composeStart = -1;
        private int composeEnd = -1;
        /** The keyboard's input type and {@code EditorInfo} options, from the native side. */
        private int inputType = InputType.TYPE_CLASS_TEXT;
        private int imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI;
        /** The keyboard's request to be told of each change to the text, or null when it made none. */
        private ExtractedTextRequest watched;

        InputProxy() {
            super(GpuiActivity.this);
            setFocusable(true);
            setFocusableInTouchMode(true);
        }

        @Override public boolean onCheckIsTextEditor() {
            return true;
        }

        @Override public InputConnection onCreateInputConnection(EditorInfo outAttrs) {
            outAttrs.inputType = inputType;
            outAttrs.imeOptions = imeOptions;
            outAttrs.initialSelStart = selectionStart();
            outAttrs.initialSelEnd = selectionEnd();
            watched = null;
            return new GpuiInputConnection(session);
        }

        int selectionStart() {
            return Math.max(0, Math.min(Selection.getSelectionStart(mirror), Selection.getSelectionEnd(mirror)));
        }

        int selectionEnd() {
            return Math.max(selectionStart(), Math.max(Selection.getSelectionStart(mirror), Selection.getSelectionEnd(mirror)));
        }

        /** The mirror as the keyboard's extracted text. The keyboard takes it for the whole field. */
        ExtractedText extracted() {
            ExtractedText extracted = new ExtractedText();
            extracted.text = mirror.toString();
            extracted.startOffset = 0;
            extracted.partialStartOffset = -1;
            extracted.partialEndOffset = -1;
            extracted.selectionStart = selectionStart();
            extracted.selectionEnd = selectionEnd();
            if (extracted.selectionStart != extracted.selectionEnd) extracted.flags |= ExtractedText.FLAG_SELECTING;
            if ((inputType & InputType.TYPE_TEXT_FLAG_MULTI_LINE) == 0) extracted.flags |= ExtractedText.FLAG_SINGLE_LINE;
            return extracted;
        }

        /** Moves the caret to {@code offset} in the mirror, collapsing the selection. */
        void moveCaret(int offset) {
            Selection.setSelection(mirror, clamp(offset, 0, mirror.length()));
        }

        /**
         * Replaces the composing text, or the selection when nothing composes, with {@code text},
         * and returns the offset where the new text starts.
         */
        int replaceTarget(CharSequence text) {
            int start = composeStart >= 0 ? composeStart : selectionStart();
            int end = composeStart >= 0 ? composeEnd : selectionEnd();
            mirror.replace(start, end, text);
            composeStart = -1;
            composeEnd = -1;
            return start;
        }

        /**
         * Takes the state the native side pushed: the document offset of the text, the text,
         * the selection and composing range in its offsets, then the input type and options.
         *
         * <p>The state of the same session counts only when it answers every edit sent so far.
         * An older one would undo the edits still on their way, and the state after the last edit
         * follows it. A state of another session is taken at once: the field changed.
         *
         * <p>The keyboard is restarted when the field changed, when its configuration changed or
         * when the text changed outside its own edits. A window that moved over the same text is
         * not a change: the mirror takes it, and a new base or selection is reported with
         * {@code updateSelection}. A selection that moved outside the mirror is reported the same way.
         *
         * <p>Both end a composition: the framework finishes it at a restart, and keyboards do when
         * their text turns up at another offset. The letters typed so far would stay in the field.
         * So when another device or the Agent writes in the field while the keyboard composes, the
         * mirror stays as the keyboard saw it and only its place in the document moves. The first
         * state without that composition brings the rest.
         */
        void applyState(long nextSession, long seq, String text, int[] state) {
            boolean fieldChanged = nextSession != session;
            if (!fieldChanged && seq != sentSeq) return;
            int oldStart = selectionStart();
            int oldEnd = selectionEnd();
            int oldComposeStart = composeStart;
            int oldComposeEnd = composeEnd;
            int oldBase = base;
            boolean textChanged = textDiffers(state, text);
            boolean editorChanged = state[5] != inputType || state[6] != imeOptions;
            if (!fieldChanged && composesAsBefore(text, state)
                    && (state[3] != composeStart || editorChanged || textChanged)) {
                base = state[0] + state[3] - composeStart;
                return;
            }
            session = nextSession;
            base = state[0];
            inputType = state[5];
            imeOptions = state[6];
            if (!text.contentEquals(mirror)) mirror.replace(0, mirror.length(), text);
            int length = mirror.length();
            int start = clamp(state[1], 0, length);
            int end = clamp(state[2], 0, length);
            Selection.setSelection(mirror, Math.min(start, end), Math.max(start, end));
            if (state[3] < 0) {
                composeStart = -1;
                composeEnd = -1;
            } else {
                composeStart = clamp(state[3], 0, length);
                composeEnd = clamp(state[4], composeStart, length);
            }
            InputMethodManager imm = getContext().getSystemService(InputMethodManager.class);
            if (imm == null) return;
            if (fieldChanged || editorChanged || textChanged) {
                imm.restartInput(this);
            } else if (base != oldBase || selectionStart() != oldStart || selectionEnd() != oldEnd
                    || composeStart != oldComposeStart || composeEnd != oldComposeEnd) {
                imm.updateSelection(this, selectionStart(), selectionEnd(), composeStart, composeEnd);
            }
            if (watched != null) imm.updateExtractedText(this, watched.token, extracted());
        }

        /** Whether the pushed state has the mirror's composing text, and the caret where it is in it. */
        private boolean composesAsBefore(String text, int[] state) {
            return composeStart >= 0 && state[3] >= 0 && state[4] <= text.length()
                    && state[1] - state[3] == selectionStart() - composeStart
                    && state[2] - state[3] == selectionEnd() - composeStart
                    && mirror.subSequence(composeStart, composeEnd).toString()
                            .equals(text.substring(state[3], state[4]));
        }

        /**
         * Whether the pushed text differs from the mirror over the text that both cover. The
         * mirror holds the text around the selection, so the window moves as the caret does, and
         * a push after one of the keyboard's own edits covers a shifted range of the same text.
         * Only the shared range is compared: it is the text the keyboard saw, and a change there
         * is one its edits do not explain.
         *
         * <p>The two are laid over each other by their document offsets, which fits a caret that
         * moved, and by what is typed at, which fits text that came or went further up (another
         * device, the Agent): the offsets moved then, and what the keyboard sees did not. Either
         * fit is the same text.
         */
        private boolean textDiffers(int[] state, String text) {
            if (sameText(state[0] - base, text)) return false;
            int typedAt = composeStart >= 0 ? composeStart : selectionStart();
            return !sameText(typedAt - (state[3] >= 0 ? state[3] : state[1]), text);
        }

        /**
         * Whether {@code text}, laid over the mirror from its offset {@code at}, is the same
         * where both have text. Two that share no text differ unless both are empty.
         */
        private boolean sameText(int at, String text) {
            int start = Math.max(0, at);
            int end = Math.min(mirror.length(), at + text.length());
            if (start >= end) return mirror.length() == 0 && text.isEmpty();
            return mirror.subSequence(start, end).toString()
                    .equals(text.substring(start - at, end - at));
        }

        /**
         * The connection the keyboard edits the mirror through. Its Editable is the mirror, so
         * the queries that BaseInputConnection answers (the text before and after the cursor, the
         * selected text, the caps mode) read the mirror. Each edit changes the mirror at once, so
         * the keyboard sees its own edit, and then goes to the native side. A connection of
         * another session than the field's refuses the edits.
         */
        private final class GpuiInputConnection extends BaseInputConnection {
            private final long connectionSession;

            GpuiInputConnection(long connectionSession) {
                super(InputProxy.this, true);
                this.connectionSession = connectionSession;
            }

            private boolean live() {
                return connectionSession == session;
            }

            /** Sends one edit to the native side. The edit's offsets are document offsets, or relative to the selection. */
            private void send(int kind, String text, int start, int end) {
                sentSeq++;
                nativeInputEdit(connectionSession, sentSeq, kind, text, start, end);
            }

            @Override public Editable getEditable() {
                return mirror;
            }

            @Override public boolean beginBatchEdit() {
                return live();
            }

            @Override public boolean endBatchEdit() {
                return live();
            }

            /**
             * Where the caret is, for the keyboards that ask with this. BaseInputConnection answers
             * null, and Doubao's voice input then takes the field's start for the caret: it put each
             * recognized phrase there.
             */
            @Override public ExtractedText getExtractedText(ExtractedTextRequest request, int flags) {
                if (!live()) return null;
                if ((flags & InputConnection.GET_EXTRACTED_TEXT_MONITOR) != 0) watched = request;
                return extracted();
            }

            @Override public boolean requestCursorUpdates(int cursorUpdateMode) {
                return false;
            }

            @Override public boolean commitText(CharSequence text, int newCursorPosition) {
                if (!live()) return false;
                int start = replaceTarget(text);
                moveCaret(start + caretAfter(text.length(), newCursorPosition));
                send(KIND_COMMIT, text.toString(), newCursorPosition, 0);
                return true;
            }

            @Override public boolean setComposingText(CharSequence text, int newCursorPosition) {
                if (!live()) return false;
                int start = replaceTarget(text);
                if (text.length() > 0) {
                    composeStart = start;
                    composeEnd = start + text.length();
                }
                moveCaret(start + caretAfter(text.length(), newCursorPosition));
                send(KIND_COMPOSE, text.toString(), newCursorPosition, 0);
                return true;
            }

            @Override public boolean finishComposingText() {
                if (!live()) return false;
                if (composeStart >= 0) {
                    composeStart = -1;
                    composeEnd = -1;
                    send(KIND_FINISH_COMPOSING, null, 0, 0);
                }
                return true;
            }

            @Override public boolean setComposingRegion(int start, int end) {
                if (!live()) return false;
                int length = mirror.length();
                int first = clamp(Math.min(start, end), 0, length);
                int last = clamp(Math.max(start, end), 0, length);
                composeStart = first == last ? -1 : first;
                composeEnd = first == last ? -1 : last;
                send(KIND_SET_COMPOSING_REGION, null, base + first, base + last);
                return true;
            }

            @Override public boolean setSelection(int start, int end) {
                if (!live()) return false;
                int length = mirror.length();
                int first = clamp(Math.min(start, end), 0, length);
                int last = clamp(Math.max(start, end), 0, length);
                Selection.setSelection(mirror, first, last);
                send(KIND_SET_SELECTION, null, base + first, base + last);
                return true;
            }

            @Override public boolean deleteSurroundingText(int beforeLength, int afterLength) {
                if (!live()) return false;
                deleteAround(beforeLength, afterLength, false);
                send(KIND_DELETE_SURROUNDING, null, beforeLength, afterLength);
                return true;
            }

            @Override public boolean deleteSurroundingTextInCodePoints(int beforeLength, int afterLength) {
                if (!live()) return false;
                deleteAround(beforeLength, afterLength, true);
                send(KIND_DELETE_SURROUNDING_CODE_POINTS, null, beforeLength, afterLength);
                return true;
            }

            /**
             * Deletes the text around the selection, excluding it, as the framework's connection
             * does: the composing text counts as part of the selection. The selection moves back
             * by what was removed before it.
             */
            private void deleteAround(int before, int after, boolean codePoints) {
                int length = mirror.length();
                int start = selectionStart();
                int end = selectionEnd();
                int oldStart = start;
                int oldEnd = end;
                if (composeStart >= 0) {
                    start = Math.min(start, composeStart);
                    end = Math.max(end, composeEnd);
                }
                int beforeStart;
                int afterEnd;
                if (codePoints) {
                    beforeStart = codePointOffset(mirror, start, -before);
                    afterEnd = codePointOffset(mirror, end, after);
                } else {
                    beforeStart = before >= start ? 0 : start - before;
                    afterEnd = after >= length - end ? length : end + after;
                }
                int removed = start - beforeStart;
                mirror.delete(end, afterEnd);
                mirror.delete(beforeStart, start);
                Selection.setSelection(mirror, oldStart - removed, oldEnd - removed);
                if (composeStart >= 0) {
                    composeStart -= removed;
                    composeEnd -= removed;
                }
            }

            /** The Backspace key: deletes the selection, or the character before the caret. */
            private void backspace() {
                int start = selectionStart();
                int end = selectionEnd();
                int from = start != end ? start : codePointOffset(mirror, start, -1);
                if (from < end) mirror.delete(from, end);
                Selection.setSelection(mirror, from);
                composeStart = -1;
                composeEnd = -1;
                send(KIND_BACKSPACE, null, 0, 0);
            }

            /** The Enter key or the keyboard's action. The native side presses Enter in GPUI. */
            private void enter() {
                send(KIND_ENTER, null, 0, 0);
            }

            @Override public boolean sendKeyEvent(KeyEvent event) {
                if (!live()) return false;
                int code = event.getKeyCode();
                if (code == KeyEvent.KEYCODE_DEL || code == KeyEvent.KEYCODE_ENTER
                        || code == KeyEvent.KEYCODE_NUMPAD_ENTER) {
                    if (event.getAction() == KeyEvent.ACTION_DOWN) {
                        if (code == KeyEvent.KEYCODE_DEL) backspace();
                        else enter();
                    }
                    return true;
                }
                // A key pressed with Ctrl, Alt or Meta is a shortcut here, so it commits no text.
                boolean chord = event.isCtrlPressed() || event.isAltPressed() || event.isMetaPressed();
                int character = event.getUnicodeChar();
                if (event.getAction() == KeyEvent.ACTION_DOWN && !chord && character != 0
                        && !Character.isISOControl(character)) {
                    return commitText(new String(Character.toChars(character)), 1);
                }
                return false;
            }

            @Override public boolean performEditorAction(int actionCode) {
                if (!live()) return false;
                finishComposingText();
                enter();
                return true;
            }

            @Override public boolean commitCorrection(CorrectionInfo correctionInfo) {
                if (!live()) return false;
                int start = correctionInfo.getOffset();
                CharSequence oldText = correctionInfo.getOldText();
                CharSequence newText = correctionInfo.getNewText();
                int end = start + oldText.length();
                if (start < 0 || end > mirror.length()) return false;
                mirror.replace(start, end, newText);
                send(KIND_REPLACE, newText.toString(), base + start, base + end);
                return true;
            }
        }
    }

    /**
     * The insets, as sent by {@link #pushInsets}: the safe area left, top, right and bottom,
     * the keyboard left, top, right and bottom, then the corner radii top-left, top-right,
     * bottom-right and bottom-left. Physical pixels.
     */
    private static native void nativeInsets(int[] insets);

    /**
     * One edit that the keyboard made to the mirror of the focused field. {@code session} is the
     * session of the connection that made it; {@code seq} counts the edits sent. The offsets
     * depend on the kind (see text_input.rs). Any thread that the keyboard calls on: the native
     * side only posts it.
     */
    private static native void nativeInputEdit(long session, long seq, int kind, String text, int start, int end);
}
