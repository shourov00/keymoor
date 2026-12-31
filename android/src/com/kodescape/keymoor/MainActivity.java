package com.kodescape.keymoor;

import android.Manifest;
import android.annotation.SuppressLint;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Message;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import android.window.OnBackInvokedDispatcher;

/** The web version in a window of its own. */
public final class MainActivity extends Activity {
    private static final int PICK = 1;
    private FrameLayout root;
    private WebView page;
    private ValueCallback<Uri[]> picked;

    @Override
    protected void onNewIntent(Intent i) {
        super.onNewIntent(i);
        if (Installer.DONE.equals(i.getAction())) Installer.answered(this, i);
    }

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        root = new FrameLayout(this);
        root.setBackgroundColor(getColor(R.color.window));
        if (Build.VERSION.SDK_INT >= 30) {
            getWindow().setDecorFitsSystemWindows(false);
            root.setOnApplyWindowInsetsListener((v, all) -> {
                Insets i = all.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                v.setPadding(i.left, i.top, i.right, i.bottom);
                return WindowInsets.CONSUMED;
            });
        } else {
            root.setFitsSystemWindows(true);
        }
        setContentView(root);
        if (Build.VERSION.SDK_INT >= 33) {
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, this::back);
        }
        open();
    }

    private void open() {
        new Thread(() -> {
            String address = Hub.address(getApplicationContext());
            runOnUiThread(() -> {
                if (isDestroyed()) return;
                if (address.startsWith("!")) {
                    new AlertDialog.Builder(this).setTitle(R.string.app_name).setMessage(address.substring(1)).setPositiveButton(android.R.string.ok, (d, w) -> finish()).setCancelable(false).show();
                } else {
                    show(address);
                }
            });
        }).start();
    }

    @SuppressLint({"SetJavaScriptEnabled", "AddJavascriptInterface"})
    private void show(String address) {
        String own = address.substring(0, address.indexOf('/', "http://".length()) + 1);
        page = new WebView(this);
        page.setBackgroundColor(getColor(R.color.window));
        WebSettings s = page.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setSupportMultipleWindows(true);
        s.setJavaScriptCanOpenWindowsAutomatically(true);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        // The page asks for the size of text itself; this would also stretch the letters of the terminal out of their cells.
        s.setTextZoom(100);
        s.setUserAgentString(s.getUserAgentString() + " Keymoor/android");
        // Only our own page is ever shown here, so nobody else reaches it.
        page.addJavascriptInterface(new Bridge(this), "keymoorAndroid");
        page.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) {
                if (r.getUrl().toString().startsWith(own)) return false;
                outside(r.getUrl());
                return true;
            }

            @Override
            public boolean onRenderProcessGone(WebView v, RenderProcessGoneDetail d) {
                root.removeView(v);
                v.destroy();
                show(address);
                return true;
            }
        });
        page.setWebChromeClient(new WebChromeClient() {
            @Override
            public boolean onCreateWindow(WebView v, boolean dialog, boolean byUser, Message result) {
                // The address of a new window only becomes known by loading it somewhere.
                WebView there = new WebView(MainActivity.this);
                there.setWebViewClient(new WebViewClient() {
                    @Override
                    public boolean shouldOverrideUrlLoading(WebView w, WebResourceRequest r) {
                        outside(r.getUrl());
                        w.post(w::destroy);
                        return true;
                    }
                });
                ((WebView.WebViewTransport) result.obj).setWebView(there);
                result.sendToTarget();
                return true;
            }

            @Override
            public boolean onShowFileChooser(WebView v, ValueCallback<Uri[]> callback, FileChooserParams wanted) {
                if (picked != null) picked.onReceiveValue(null);
                picked = callback;
                Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*");
                i.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, wanted.getMode() == FileChooserParams.MODE_OPEN_MULTIPLE);
                try {
                    startActivityForResult(i, PICK);
                } catch (ActivityNotFoundException e) {
                    picked = null;
                    return false;
                }
                return true;
            }
        });
        root.addView(page, new FrameLayout.LayoutParams(-1, -1));
        page.loadUrl(address);
        page.requestFocus();
    }

    private void outside(Uri u) {
        if (!"https".equals(u.getScheme()) && !"http".equals(u.getScheme())) return;
        try {
            startActivity(new Intent(Intent.ACTION_VIEW, u).addCategory(Intent.CATEGORY_BROWSABLE));
        } catch (ActivityNotFoundException e) {
            new AlertDialog.Builder(this).setMessage(R.string.no_browser).setPositiveButton(android.R.string.ok, null).show();
        }
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        if (request != PICK || picked == null) return;
        Uri[] all = null;
        if (result == RESULT_OK && data != null) {
            if (data.getClipData() != null) {
                all = new Uri[data.getClipData().getItemCount()];
                for (int i = 0; i < all.length; i++) all[i] = data.getClipData().getItemAt(i).getUri();
            } else if (data.getData() != null) {
                all = new Uri[] {data.getData()};
            }
        }
        picked.onReceiveValue(all);
        picked = null;
    }

    /** The page closes what is on top, if anything is; otherwise the app goes to the background with its connections. */
    private void back() {
        if (page == null) {
            finish();
            return;
        }
        page.evaluateJavascript("window.keymoorBack ? window.keymoorBack() : false", closed -> {
            if (!"true".equals(closed)) moveTaskToBack(true);
        });
    }

    @SuppressWarnings("deprecation")
    @Override
    public void onBackPressed() {
        back();
    }

    @Override
    public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        if (page != null) page.evaluateJavascript("dispatchEvent(new Event('textsize'))", null);
    }

    void look(boolean light) {
        int c = getColor(light ? R.color.light : R.color.dark);
        root.setBackgroundColor(c);
        if (page != null) page.setBackgroundColor(c);
        getWindow().setStatusBarColor(c);
        getWindow().setNavigationBarColor(c);
        View all = getWindow().getDecorView();
        int buttons = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
        all.setSystemUiVisibility(light ? all.getSystemUiVisibility() | buttons : all.getSystemUiVisibility() & ~buttons);
        if (Build.VERSION.SDK_INT >= 30) {
            int bars = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
            all.getWindowInsetsController().setSystemBarsAppearance(light ? bars : 0, bars);
        }
    }

    void askForNotifications() {
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, 0);
        }
    }

    @Override
    protected void onDestroy() {
        if (isFinishing()) stopService(new Intent(this, OpenService.class));
        if (page != null) page.destroy();
        super.onDestroy();
    }
}
