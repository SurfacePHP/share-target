package dev.surfacephp.plugins.sharetarget;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Bundle;
import android.widget.ProgressBar;
import android.widget.Toast;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.*;
import java.util.concurrent.atomic.AtomicBoolean;
import org.json.JSONArray;
import org.json.JSONObject;

public final class ReceiveActivity extends Activity {
    private static final AtomicBoolean copying = new AtomicBoolean();
    private static final long MAX_BYTES = 32L * 1024 * 1024;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        Intent intent = getIntent();
        if (state != null || (!Intent.ACTION_SEND.equals(intent.getAction())
                && !Intent.ACTION_SEND_MULTIPLE.equals(intent.getAction()))) { finish(); return; }
        setContentView(new ProgressBar(this));
        new AlertDialog.Builder(this).setMessage("Import shared content into this app?")
                .setNegativeButton(android.R.string.cancel, (dialog, which) -> finish())
                .setOnCancelListener(dialog -> finish())
                .setPositiveButton(android.R.string.ok, (dialog, which) -> {
                    if (!copying.compareAndSet(false, true)) { failed(); return; }
                    new Thread(() -> {
                        try {
                            receive(intent);
                            runOnUiThread(() -> {
                                if (isDestroyed() || isFinishing()) return;
                                Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
                                if (launch != null) startActivity(launch);
                                finish();
                            });
                        } catch (Exception invalid) {
                            runOnUiThread(this::failed);
                        } finally {
                            copying.set(false);
                        }
                    }, "surface-share-import").start();
                }).show();
    }

    private void failed() {
        Toast.makeText(this, "Could not import the share. Check file permissions and inbox limits.",
                Toast.LENGTH_LONG).show();
        finish();
    }

    private void receive(Intent intent) throws Exception {
        Set<Uri> uris = new LinkedHashSet<>();
        if (Intent.ACTION_SEND.equals(intent.getAction())) {
            Uri stream = intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri.class);
            if (stream != null) uris.add(stream);
        } else {
            List<Uri> streams = intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri.class);
            if (streams != null) uris.addAll(streams);
        }
        CharSequence text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT);
        ClipData clip = intent.getClipData();
        if (clip != null) {
            for (int i = 0; i < clip.getItemCount(); i++) {
                ClipData.Item item = clip.getItemAt(i);
                if (item.getUri() != null) uris.add(item.getUri());
                if (text == null) text = item.getText();
            }
        }
        if (uris.size() > 8 || (text != null && text.length() > 65536)
                || (uris.isEmpty() && (text == null || text.length() == 0))) throw new IOException();
        File root = ShareTarget.inbox(this);
        File[] stale = root.listFiles(file -> file.getName().matches("tmp-[0-9a-f]{32}"));
        if (stale != null) for (File dir : stale) ShareTarget.discard(dir);
        if (ShareTarget.entries(root).length >= 8) throw new IOException();
        String id = UUID.randomUUID().toString().replace("-", "");
        File stage = new File(root, "tmp-" + id);
        File target = new File(root, id);
        if (!stage.mkdir()) throw new IOException();
        try {
            JSONArray files = new JSONArray();
            long remaining = MAX_BYTES;
            for (Uri uri : uris) {
                if (uri == null || !"content".equals(uri.getScheme()) || uri.getAuthority() == null ||
                        uri.getAuthority().contains("@") ||
                        checkUriPermission(uri, android.os.Process.myPid(), android.os.Process.myUid(),
                                Intent.FLAG_GRANT_READ_URI_PERMISSION) != PackageManager.PERMISSION_GRANTED) {
                    throw new IOException();
                }
                android.content.pm.ProviderInfo provider = getPackageManager().resolveContentProvider(uri.getAuthority(), 0);
                if (provider == null || provider.applicationInfo.uid == android.os.Process.myUid()) throw new IOException();
                String name = "attachment-" + files.length();
                File output = new File(stage, name);
                try (InputStream input = getContentResolver().openInputStream(uri);
                     OutputStream out = new FileOutputStream(output)) {
                    if (input == null) throw new IOException();
                    byte[] buffer = new byte[65536];
                    int read;
                    while ((read = input.read(buffer)) != -1) {
                        remaining -= read;
                        if (remaining < 0) throw new IOException();
                        out.write(buffer, 0, read);
                    }
                }
                files.put(new JSONObject().put("path", new File(target, name).getAbsolutePath())
                        .put("bytes", output.length()).put("mime", getContentResolver().getType(uri)));
            }
            JSONObject share = new JSONObject().put("id", id).put("files", files)
                    .put("text", text == null ? JSONObject.NULL : text.toString());
            Files.write(new File(stage, "share.json").toPath(), share.toString().getBytes(StandardCharsets.UTF_8));
            if (!stage.renameTo(target)) throw new IOException();
        } finally {
            if (stage.exists()) ShareTarget.discard(stage);
        }
    }
}
