package com.kodescape.keymoor;

import android.content.Context;
import android.content.res.AssetManager;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;

/** Serves the page from inside the app, once for as long as the process lives. */
final class Hub {
    private static String address;

    static {
        System.loadLibrary("keymoor");
    }

    private static native String start(String data, String web);

    /** Takes a moment the first time. Starts with "!" if it did not work. */
    static synchronized String address(Context c) {
        if (address != null && !address.startsWith("!")) return address;
        try {
            address = start(new File(c.getFilesDir(), "hub").getPath(), unpack(c).getPath());
        } catch (IOException e) {
            address = "!" + e.getMessage();
        }
        return address;
    }

    /** The page's files, in a folder that belongs to this version of the app. */
    private static File unpack(Context c) throws IOException {
        File all = new File(c.getFilesDir(), "web");
        String version;
        try {
            version = Long.toString(c.getPackageManager().getPackageInfo(c.getPackageName(), 0).lastUpdateTime);
        } catch (android.content.pm.PackageManager.NameNotFoundException e) {
            throw new IOException(e);
        }
        File now = new File(all, version);
        if (now.isDirectory()) return now;
        delete(all);
        File half = new File(all, "half");
        copy(c.getAssets(), "web", half);
        if (!half.renameTo(now)) throw new IOException("The app's files could not be unpacked. Is the storage full?");
        return now;
    }

    private static void copy(AssetManager from, String path, File to) throws IOException {
        String[] inside = from.list(path);
        if (inside != null && inside.length > 0) {
            Files.createDirectories(to.toPath());
            for (String n : inside) copy(from, path + "/" + n, new File(to, n));
            return;
        }
        try (InputStream in = from.open(path); OutputStream out = new FileOutputStream(to)) {
            byte[] b = new byte[1 << 16];
            for (int n; (n = in.read(b)) > 0; ) out.write(b, 0, n);
        }
    }

    private static void delete(File f) {
        File[] inside = f.listFiles();
        if (inside != null) for (File i : inside) delete(i);
        f.delete();
    }
}
