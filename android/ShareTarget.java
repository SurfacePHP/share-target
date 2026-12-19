package dev.surfacephp.plugins.sharetarget;

import android.app.Activity;
import android.content.Context;
import dev.surfacephp.app.SurfacePlugin;
import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.Comparator;
import java.util.function.Consumer;
import org.json.JSONException;
import org.json.JSONObject;

public final class ShareTarget implements SurfacePlugin {
    static File inbox(Context context) throws IOException {
        File root = new File(context.getNoBackupFilesDir(), "surface-inbox");
        if (!root.isDirectory() && !root.mkdirs()) throw new IOException();
        return root;
    }

    static File[] entries(File root) throws IOException {
        File[] files = root.listFiles(file -> file.getName().matches("[a-f0-9]{32}") && file.isDirectory());
        if (files == null) throw new IOException();
        Arrays.sort(files, Comparator.comparingLong(File::lastModified).thenComparing(File::getName));
        return files;
    }

    static boolean discard(File dir) {
        File[] files = dir.listFiles();
        if (files != null) for (File file : files) file.delete();
        return dir.delete();
    }

    @Override public void call(Activity host, String op, JSONObject args, Consumer<JSONObject> done) {
        JSONObject result = new JSONObject();
        try {
            File root = inbox(host);
            Object value;
            if ("peek".equals(op)) {
                File[] entries = entries(root);
                value = entries.length == 0 ? JSONObject.NULL :
                        new JSONObject(new String(Files.readAllBytes(new File(entries[0], "share.json").toPath()),
                                StandardCharsets.UTF_8));
            } else if ("remove".equals(op) && args.optString("id").matches("[a-f0-9]{32}")) {
                File target = new File(root, args.getString("id"));
                value = !target.exists() || discard(target);
            } else throw new IOException();
            result.put("ok", true).put("value", value);
        } catch (IOException | JSONException error) {
            try {
                result = new JSONObject().put("ok", false).put("error", "inbox_error");
            } catch (JSONException impossible) { throw new AssertionError(impossible); }
        }
        done.accept(result);
    }
}
