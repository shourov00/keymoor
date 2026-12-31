package com.kodescape.keymoor;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Intent;
import android.net.Uri;
import android.os.Environment;
import android.provider.MediaStore;
import android.util.Base64;
import android.webkit.JavascriptInterface;
import java.io.IOException;
import java.io.OutputStream;

/** What a page in a browser can do and one in an app's window cannot. Called on a thread of the page. */
final class Bridge {
    private final MainActivity app;
    private Uri file;
    private OutputStream out;

    Bridge(MainActivity app) {
        this.app = app;
    }

    /** Saves a file in Downloads, piece by piece. */
    @JavascriptInterface
    public synchronized boolean saveStart(String name, String type) {
        saveEnd(false);
        ContentValues v = new ContentValues();
        v.put(MediaStore.Downloads.DISPLAY_NAME, name);
        v.put(MediaStore.Downloads.MIME_TYPE, type.isEmpty() ? "application/octet-stream" : type);
        v.put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS);
        v.put(MediaStore.Downloads.IS_PENDING, 1);
        try {
            ContentResolver r = app.getContentResolver();
            file = r.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, v);
            out = file == null ? null : r.openOutputStream(file);
            return out != null;
        } catch (IOException | RuntimeException e) {
            saveEnd(false);
            return false;
        }
    }

    @JavascriptInterface
    public synchronized boolean savePart(String base64) {
        try {
            out.write(Base64.decode(base64, Base64.DEFAULT));
            return true;
        } catch (IOException | RuntimeException e) {
            saveEnd(false);
            return false;
        }
    }

    @JavascriptInterface
    public synchronized boolean saveEnd(boolean good) {
        boolean ok = good && file != null;
        try {
            if (out != null) out.close();
        } catch (IOException e) {
            ok = false;
        }
        if (file != null) {
            if (ok) {
                ContentValues v = new ContentValues();
                v.put(MediaStore.Downloads.IS_PENDING, 0);
                app.getContentResolver().update(file, v, null, null);
            } else {
                app.getContentResolver().delete(file, null, null);
            }
        }
        file = null;
        out = null;
        return ok;
    }

    @JavascriptInterface
    public String clipboard() {
        ClipData d = app.getSystemService(ClipboardManager.class).getPrimaryClip();
        CharSequence t = d == null || d.getItemCount() == 0 ? null : d.getItemAt(0).coerceToText(app);
        return t == null ? "" : t.toString();
    }

    /** The page may be light while the device is dark, and the bars around it follow the page. */
    @JavascriptInterface
    public void look(boolean light) {
        app.runOnUiThread(() -> app.look(light));
    }

    /** What the user chose in the system's settings, 1 being normal. */
    @JavascriptInterface
    public float textSize() {
        return app.getResources().getConfiguration().fontScale;
    }

    /** Hands the update that the hub downloaded to Android; see Installer. */
    @JavascriptInterface
    public String install(String path) {
        return Installer.install(app, path);
    }

    /** While something is open, Android leaves the app alone in the background. */
    @JavascriptInterface
    public void open(int connections) {
        app.runOnUiThread(() -> {
            Intent i = new Intent(app, OpenService.class).putExtra("connections", connections);
            if (connections <= 0) {
                app.stopService(i);
                return;
            }
            app.askForNotifications();
            try {
                app.startForegroundService(i);
            } catch (IllegalStateException e) {
                // Android only allows it while the app is in front. The connections then last as long as Android lets them.
            }
        });
    }
}
