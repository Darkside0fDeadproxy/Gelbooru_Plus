package com.gelbooruplus.app;

import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.media.MediaScannerConnection;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.provider.MediaStore;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;

public class MediaSaver {

    private static String cleanSub(String subFolder) {
        if (subFolder == null) return "";
        String s = subFolder.trim().replaceAll("[^a-zA-Z0-9._-]", "_");
        return s.equals("_") ? "" : s;
    }

    public static boolean existsInGallery(Context ctx, String fileName, boolean isVideo, String subFolder) {
        String sub = cleanSub(subFolder);
        if (Build.VERSION.SDK_INT >= 29) {
            String baseRel = isVideo ? Environment.DIRECTORY_MOVIES : Environment.DIRECTORY_PICTURES;
            String relPath = baseRel + "/GelbooruPlus" + (sub.isEmpty() ? "/" : "/" + sub + "/");
            Uri collection = isVideo
                    ? MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
                    : MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY);
            String[] proj = { MediaStore.MediaColumns._ID };
            String sel = MediaStore.MediaColumns.DISPLAY_NAME + "=? AND " + MediaStore.MediaColumns.RELATIVE_PATH + "=?";
            String[] args = { fileName, relPath };
            try (Cursor c = ctx.getContentResolver().query(collection, proj, sel, args, null)) {
                return c != null && c.moveToFirst();
            } catch (Exception ignored) {
                return false;
            }
        } else {
            File base = Environment.getExternalStoragePublicDirectory(
                    isVideo ? Environment.DIRECTORY_MOVIES : Environment.DIRECTORY_PICTURES
            );
            File dir = sub.isEmpty() ? new File(base, "GelbooruPlus") : new File(new File(base, "GelbooruPlus"), sub);
            return new File(dir, fileName).exists();
        }
    }

    public static String saveFileToGallery(
            Context ctx,
            String srcPath,
            String fileName,
            String mimeType,
            String subFolder
    ) {
        File srcFile = new File(srcPath);
        try {
            if (!srcFile.exists()) return "ERR:Source file missing";
            String mime = (mimeType == null || mimeType.isEmpty()) ? "application/octet-stream" : mimeType;
            boolean isVideo = mime.startsWith("video/");
            String sub = cleanSub(subFolder);

            if (existsInGallery(ctx, fileName, isVideo, sub)) {
                srcFile.delete();
                return "SKIPPED";
            }

            if (Build.VERSION.SDK_INT >= 29) {
                String baseRel = isVideo ? Environment.DIRECTORY_MOVIES : Environment.DIRECTORY_PICTURES;
                String relPath = baseRel + "/GelbooruPlus" + (sub.isEmpty() ? "" : "/" + sub);
                Uri collection = isVideo
                        ? MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
                        : MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY);

                ContentValues values = new ContentValues();
                values.put(MediaStore.MediaColumns.DISPLAY_NAME, fileName);
                values.put(MediaStore.MediaColumns.MIME_TYPE, mime);
                values.put(MediaStore.MediaColumns.RELATIVE_PATH, relPath);
                values.put(MediaStore.MediaColumns.IS_PENDING, 1);

                ContentResolver resolver = ctx.getContentResolver();
                Uri uri = resolver.insert(collection, values);
                if (uri == null) {
                    srcFile.delete();
                    return "ERR:MediaStore insert returned null";
                }

                try (InputStream in = new FileInputStream(srcFile);
                     OutputStream out = resolver.openOutputStream(uri)) {
                    if (out == null) {
                        resolver.delete(uri, null, null);
                        srcFile.delete();
                        return "ERR:Failed to open output stream";
                    }
                    byte[] buf = new byte[16384];
                    int len;
                    while ((len = in.read(buf)) > 0) {
                        out.write(buf, 0, len);
                    }
                } catch (Exception e) {
                    resolver.delete(uri, null, null);
                    srcFile.delete();
                    return "ERR:" + e.getMessage();
                }

                ContentValues done = new ContentValues();
                done.put(MediaStore.MediaColumns.IS_PENDING, 0);
                resolver.update(uri, done, null, null);
                srcFile.delete();
                return "SAVED";
            } else {
                File base = Environment.getExternalStoragePublicDirectory(
                        isVideo ? Environment.DIRECTORY_MOVIES : Environment.DIRECTORY_PICTURES
                );
                File dir = sub.isEmpty() ? new File(base, "GelbooruPlus") : new File(new File(base, "GelbooruPlus"), sub);
                if (!dir.exists()) dir.mkdirs();
                File dst = new File(dir, fileName);
                try (InputStream in = new FileInputStream(srcFile);
                     OutputStream out = new FileOutputStream(dst)) {
                    byte[] buf = new byte[16384];
                    int len;
                    while ((len = in.read(buf)) > 0) {
                        out.write(buf, 0, len);
                    }
                }
                MediaScannerConnection.scanFile(ctx, new String[]{dst.getAbsolutePath()}, new String[]{mime}, null);
                srcFile.delete();
                return "SAVED";
            }
        } catch (Exception e) {
            srcFile.delete();
            return "ERR:" + e.getMessage();
        }
    }
}
