package cc.drifting.next;

import android.graphics.Rect;
import android.view.ActionMode;
import android.view.Menu;
import android.view.MenuItem;
import android.view.View;

/**
 * The system's toolbar floating over text. The app draws the text itself, so it says what the
 * toolbar has and where the words are, and hears through {@link Answer} what was taken. Main
 * thread.
 */
final class TextMenu extends ActionMode.Callback2 {
    /** The system's own items, by the numbers the app has for them; any other is the app's. */
    private static final int[] IDS = {
        android.R.id.cut, android.R.id.copy, android.R.id.paste, android.R.id.selectAll
    };
    private static final int[] TITLES = {
        android.R.string.cut, android.R.string.copy, android.R.string.paste,
        android.R.string.selectAll
    };
    static final int PASTE = 2;

    /** Called once. {@code item} is one of those the app gave, or -1 when none was taken. */
    interface Answer {
        void taken(int item);
    }

    private final int[] items;
    private final String[] words;
    private final boolean paste;
    private final Rect over;
    private Answer answer;

    /**
     * @param items for each item its number, or -1 for one of the app's own, whose title is in
     *         {@code words}
     * @param paste whether there is something to paste; without it that item is left out
     * @param over the words or the caret, in the window
     */
    TextMenu(int[] items, String[] words, boolean paste, Rect over, Answer answer) {
        this.items = items;
        this.words = words;
        this.paste = paste;
        this.over = over;
        this.answer = answer;
    }

    @Override public boolean onCreateActionMode(ActionMode mode, Menu menu) {
        for (int at = 0; at < items.length; at++) {
            int item = items[at];
            if (item == PASTE && !paste) {
                continue;
            }
            MenuItem shown = item < 0
                    ? menu.add(Menu.NONE, Menu.FIRST + at, at, words[at])
                    : menu.add(Menu.NONE, IDS[item], at, TITLES[item]);
            shown.setShowAsAction(MenuItem.SHOW_AS_ACTION_IF_ROOM);
        }
        return menu.size() > 0;
    }

    @Override public boolean onPrepareActionMode(ActionMode mode, Menu menu) {
        return false;
    }

    @Override public boolean onActionItemClicked(ActionMode mode, MenuItem item) {
        answer(item.getOrder());
        mode.finish();
        return true;
    }

    @Override public void onDestroyActionMode(ActionMode mode) {
        answer(-1);
    }

    @Override public void onGetContentRect(ActionMode mode, View view, Rect out) {
        out.set(over);
    }

    void answer(int item) {
        Answer once = answer;
        answer = null;
        if (once != null) {
            once.taken(item);
        }
    }
}
