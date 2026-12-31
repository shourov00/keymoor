package com.kodescape.keymoor;

import android.app.Activity;
import android.app.AlertDialog;
import android.app.PendingIntent;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/** Hands a newer version, which the hub downloaded and checked, to Android's installer. */
final class Installer {
    static final String DONE = "com.kodescape.keymoor.INSTALLED";

    private Installer() {}

    /** "allow" when the user first has to let Keymoor install apps, "started" once Android has it, or why not. */
    static String install(Activity app, String path) {
        File file = new File(path);
        File folder = new File(new File(app.getFilesDir(), "hub"), "update");
        if (!folder.equals(file.getParentFile()) || !file.getName().endsWith(".apk") || !file.isFile()) return "The update was not found.";
        if (!app.getPackageManager().canRequestPackageInstalls()) {
            app.startActivity(new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:" + app.getPackageName())));
            return "allow";
        }
        PackageInstaller system = app.getPackageManager().getPackageInstaller();
        PackageInstaller.SessionParams params = new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
        params.setAppPackageName(app.getPackageName());
        // Once Keymoor installed itself, Android 12 and later let it update without asking again.
        if (Build.VERSION.SDK_INT >= 31) params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED);
        try {
            int id = system.createSession(params);
            try (PackageInstaller.Session s = system.openSession(id)) {
                try (OutputStream out = s.openWrite("keymoor.apk", 0, file.length()); InputStream in = new FileInputStream(file)) {
                    byte[] b = new byte[1 << 16];
                    for (int n; (n = in.read(b)) > 0; ) out.write(b, 0, n);
                    s.fsync(out);
                }
                Intent back = new Intent(app, MainActivity.class).setAction(DONE);
                PendingIntent result = PendingIntent.getActivity(app, id, back, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_MUTABLE);
                s.commit(result.getIntentSender());
            }
            return "started";
        } catch (IOException | RuntimeException e) {
            return "Android did not take the update: " + e.getMessage();
        }
    }

    /** Android asks the user to confirm, or says why it did not install. */
    static void answered(Activity app, Intent i) {
        int status = i.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            @SuppressWarnings("deprecation") // The form with a class needs Android 13.
            Intent confirm = i.getParcelableExtra(Intent.EXTRA_INTENT);
            if (confirm != null) app.startActivity(confirm);
        } else if (status != PackageInstaller.STATUS_SUCCESS && status != PackageInstaller.STATUS_FAILURE_ABORTED) {
            String why = i.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE);
            new AlertDialog.Builder(app).setTitle("The update was not installed").setMessage(why == null ? "Android gave no reason." : why).setPositiveButton(android.R.string.ok, null).show();
        }
    }
}
