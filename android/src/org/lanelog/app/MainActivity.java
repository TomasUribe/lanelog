package org.lanelog.app;

import android.Manifest;
import android.annotation.SuppressLint;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.print.PrintManager;
import android.speech.tts.TextToSpeech;
import android.util.Base64;
import android.view.WindowManager;
import android.webkit.JavascriptInterface;
import android.webkit.JsResult;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.util.Collections;
import java.util.Locale;

/** Shows the screens and gives them files, Bluetooth, voice and sharing. The thinking happens in the Rust core. */
public class MainActivity extends Activity {
    /** An address that only exists inside this app. */
    private static final String HOST = "app.lanelog.invalid";
    private static final int PICK = 1, ALLOW = 2;

    private WebView web;
    private Goggles goggles;
    private TextToSpeech voice;
    private ValueCallback<Uri[]> picked;

    @Override @SuppressLint("SetJavaScriptEnabled") protected void onCreate(Bundle state) {
        super.onCreate(state);
        goggles = new Goggles(getApplicationContext(), new Goggles.Listener() {
            @Override public void ready() { tell(0, ""); }
            @Override public void data(byte[] m) { tell(1, Base64.encodeToString(m, Base64.NO_WRAP)); }
            @Override public void closed(String why) { tell(2, why); }
        });
        web = new WebView(this);
        web.setBackgroundColor(getColor(R.color.page));
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        s.setBlockNetworkLoads(true);
        web.addJavascriptInterface(new Bridge(), "Android");
        web.setWebViewClient(new Pages());
        web.setWebChromeClient(new Dialogs());
        setContentView(web);
        if (state == null || web.restoreState(state) == null) web.loadUrl("https://" + HOST + "/");
    }

    @Override protected void onSaveInstanceState(Bundle out) { super.onSaveInstanceState(out); web.saveState(out); }
    @Override @SuppressWarnings("deprecation") public void onBackPressed() { if (web.canGoBack()) web.goBack(); else super.onBackPressed(); }
    @Override protected void onDestroy() {
        goggles.end();
        if (voice != null) voice.shutdown();
        web.destroy();
        super.onDestroy();
    }

    private void tell(int kind, String data) { web.evaluateJavascript("engine.event(" + kind + "," + org.json.JSONObject.quote(data) + ")", null); }

    /** Serves the pages packed inside the app, and nothing else. */
    private final class Pages extends WebViewClient {
        @Override public WebResourceResponse shouldInterceptRequest(WebView v, WebResourceRequest r) {
            String path = r.getUrl().getPath();
            if (HOST.equals(r.getUrl().getHost()) && path != null) {
                String name = path.equals("/") ? "index.html" : path.substring(1);
                String type = name.endsWith(".html") ? "text/html" : name.endsWith(".js") ? "text/javascript" : name.endsWith(".css") ? "text/css" : name.endsWith(".txt") ? "text/plain" : "application/wasm";
                try {
                    WebResourceResponse out = new WebResourceResponse(type, "utf-8", getAssets().open(name));
                    out.setResponseHeaders(Collections.singletonMap("Content-Security-Policy",
                        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'"));
                    return out;
                } catch (IOException e) { /* not part of the app */ }
            }
            return new WebResourceResponse("text/plain", "utf-8", 404, "Not found", null, new ByteArrayInputStream(new byte[0]));
        }
        @Override public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) { return !HOST.equals(r.getUrl().getHost()); }
    }

    private final class Dialogs extends WebChromeClient {
        @Override public boolean onJsConfirm(WebView v, String url, String message, JsResult answer) {
            new AlertDialog.Builder(MainActivity.this).setMessage(message)
                .setPositiveButton(android.R.string.ok, (d, w) -> answer.confirm())
                .setNegativeButton(android.R.string.cancel, (d, w) -> answer.cancel())
                .setOnCancelListener(d -> answer.cancel()).show();
            return true;
        }
        @Override public boolean onShowFileChooser(WebView v, ValueCallback<Uri[]> result, FileChooserParams p) {
            if (picked != null) picked.onReceiveValue(null);
            picked = result;
            Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
                .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, p.getMode() == FileChooserParams.MODE_OPEN_MULTIPLE);
            startActivityForResult(i, PICK);
            return true;
        }
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        if (request != PICK || picked == null) return;
        Uri[] files = null;
        if (result == RESULT_OK && data != null) {
            ClipData many = data.getClipData();
            if (many != null) {
                files = new Uri[many.getItemCount()];
                for (int i = 0; i < files.length; i++) files[i] = many.getItemAt(i).getUri();
            } else if (data.getData() != null) files = new Uri[] {data.getData()};
        }
        picked.onReceiveValue(files);
        picked = null;
    }

    private String[] permissions() {
        return Build.VERSION.SDK_INT >= 31 ? new String[] {Manifest.permission.BLUETOOTH_CONNECT, Manifest.permission.BLUETOOTH_SCAN}
            : new String[] {Manifest.permission.ACCESS_FINE_LOCATION};
    }
    private boolean allowed() {
        for (String p : permissions()) if (checkSelfPermission(p) != PackageManager.PERMISSION_GRANTED) return false;
        return true;
    }
    @Override public void onRequestPermissionsResult(int request, String[] names, int[] results) {
        if (request != ALLOW) return;
        if (allowed()) goggles.open(); else tell(2, "LaneLog needs permission to use Bluetooth. You can allow it in Android's app settings");
    }

    /** What the screens can ask of the phone. Called on a background thread. */
    private final class Bridge {
        private File file(String kind, String name) {
            // names come from our own core, but a path must never leave the app's folder
            if (!kind.matches("[a-z]+") || !name.matches("[A-Za-z0-9_-][A-Za-z0-9._-]*")) throw new IllegalArgumentException(name);
            return new File(new File(getFilesDir(), kind), name);
        }
        private void write(File f, byte[] data) throws IOException {
            File dir = f.getParentFile(), half = new File(dir, f.getName() + ".tmp");
            if (!dir.isDirectory() && !dir.mkdirs()) throw new IOException("no folder");
            try (FileOutputStream o = new FileOutputStream(half)) { o.write(data); o.getFD().sync(); }
            // swap in one step, so a full phone never leaves half a file
            if (!half.renameTo(f)) throw new IOException("no swap");
        }

        @JavascriptInterface public String get(String kind, String name) throws IOException {
            File f = file(kind, name);
            return f.exists() ? Base64.encodeToString(Files.readAllBytes(f.toPath()), Base64.NO_WRAP) : null;
        }
        @JavascriptInterface public boolean put(String kind, String name, String data) {
            try { write(file(kind, name), Base64.decode(data, Base64.DEFAULT)); return true; } catch (IOException e) { return false; }
        }
        @JavascriptInterface public boolean remove(String kind, String name) { return file(kind, name).delete(); }
        @JavascriptInterface public String list(String kind) {
            String[] names = file(kind, "x").getParentFile().list((d, n) -> !n.endsWith(".tmp"));
            return names == null ? "" : String.join("\n", names);
        }

        @JavascriptInterface public void bleOpen() { runOnUiThread(() -> { if (allowed()) goggles.open(); else requestPermissions(permissions(), ALLOW); }); }
        @JavascriptInterface public void bleSend(String data) { byte[] b = Base64.decode(data, Base64.DEFAULT); runOnUiThread(() -> goggles.send(b)); }
        @JavascriptInterface public void bleClose() { runOnUiThread(() -> goggles.close()); }

        @JavascriptInterface public void share(String name, String type, String data) throws IOException {
            File dir = Shared.folder(MainActivity.this);
            File[] old = dir.listFiles();
            if (old != null) for (File f : old) f.delete();
            write(new File(dir, name.replaceAll("[^A-Za-z0-9._-]", "")), Base64.decode(data, Base64.DEFAULT));
            Uri uri = new Uri.Builder().scheme("content").authority("org.lanelog.app.shared").appendPath(name.replaceAll("[^A-Za-z0-9._-]", "")).build();
            Intent send = new Intent(Intent.ACTION_SEND).setType(type.split(";")[0]).putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            send.setClipData(ClipData.newRawUri(name, uri));
            startActivity(Intent.createChooser(send, name));
        }
        @JavascriptInterface public void print(String title) {
            runOnUiThread(() -> ((PrintManager) getSystemService(Context.PRINT_SERVICE)).print(title, web.createPrintDocumentAdapter(title), null));
        }
        @JavascriptInterface public void awake(boolean on) {
            runOnUiThread(() -> { if (on) getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON); else getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON); });
        }
        @JavascriptInterface public void buzz(int ms) {
            ((Vibrator) getSystemService(Context.VIBRATOR_SERVICE)).vibrate(VibrationEffect.createOneShot(Math.max(1, Math.min(ms, 2000)), VibrationEffect.DEFAULT_AMPLITUDE));
        }
        @JavascriptInterface public void say(String text) {
            runOnUiThread(() -> {
                if (voice != null) { voice.speak(text, TextToSpeech.QUEUE_FLUSH, null, "coach"); return; }
                voice = new TextToSpeech(MainActivity.this, status -> runOnUiThread(() -> {
                    if (status != TextToSpeech.SUCCESS || voice == null) return;
                    voice.setLanguage(Locale.UK);
                    voice.speak(text, TextToSpeech.QUEUE_FLUSH, null, "coach");
                }));
            });
        }
    }
}
