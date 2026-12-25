package com.kodescape.keymoor;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Intent;
import android.os.IBinder;

/** Shows that connections are open, which keeps Android from ending them. */
public final class OpenService extends Service {
    private static final String CHANNEL = "open";

    @Override
    public int onStartCommand(Intent i, int flags, int id) {
        int n = i == null ? 1 : i.getIntExtra("connections", 1);
        NotificationManager m = getSystemService(NotificationManager.class);
        m.createNotificationChannel(new NotificationChannel(CHANNEL, getString(R.string.open_channel), NotificationManager.IMPORTANCE_LOW));
        PendingIntent back = PendingIntent.getActivity(this, 0, new Intent(this, MainActivity.class), PendingIntent.FLAG_IMMUTABLE);
        startForeground(1, new Notification.Builder(this, CHANNEL).setSmallIcon(R.drawable.mark).setContentTitle(getString(R.string.app_name))
            .setContentText(getResources().getQuantityString(R.plurals.open, n, n)).setContentIntent(back).setOngoing(true).build());
        return START_NOT_STICKY;
    }

    @Override
    public void onTaskRemoved(Intent i) {
        stopSelf();
    }

    @Override
    public IBinder onBind(Intent i) {
        return null;
    }
}
