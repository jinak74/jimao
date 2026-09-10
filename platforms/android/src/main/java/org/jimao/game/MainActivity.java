package org.jimao.game;

import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.provider.DocumentsContract;
import android.text.InputType;
import android.util.Log;
import android.view.DisplayCutout;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.inputmethod.EditorInfo;

import com.google.androidgamesdk.GameActivity;

import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.concurrent.atomic.AtomicReference;

public final class MainActivity extends GameActivity {
    private static final int PICK_GAME_FOLDER = 301;
    private static final String TAG = "JIMAO";
    private static final String[] DOCUMENT_COLUMNS = {
        DocumentsContract.Document.COLUMN_DOCUMENT_ID,
        DocumentsContract.Document.COLUMN_DISPLAY_NAME,
        DocumentsContract.Document.COLUMN_MIME_TYPE,
    };

    static {
        System.loadLibrary("jimao");
    }

    private enum ImportPhase { IDLE, PICKING, COPYING, VALIDATING, CANCELLED }

    private final AtomicReference<ImportPhase> importPhase = new AtomicReference<>(ImportPhase.IDLE);

    private static native void nativeImportStarted();
    private static native void nativeImportProgress(long bytes);
    private static native boolean nativeImportDone(String path);
    private static native void nativeImportFailed(String reason);
    private static native void nativeImportCancelled();

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        hideSystemBars();
        View content = findViewById(android.R.id.content);
        content.setOnApplyWindowInsetsListener((view, insets) -> {
            DisplayCutout cutout = insets.getDisplayCutout();
            view.setPadding(
                cutout == null ? 0 : cutout.getSafeInsetLeft(),
                cutout == null ? 0 : cutout.getSafeInsetTop(),
                cutout == null ? 0 : cutout.getSafeInsetRight(),
                cutout == null ? 0 : cutout.getSafeInsetBottom()
            );
            return insets;
        });
        content.requestApplyInsets();
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus) {
            hideSystemBars();
        }
    }

    @SuppressWarnings("deprecation")
    private void hideSystemBars() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            getWindow().setDecorFitsSystemWindows(false);
            WindowInsetsController controller = getWindow().getInsetsController();
            if (controller != null) {
                controller.hide(WindowInsets.Type.systemBars());
                controller.setSystemBarsBehavior(
                    WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                );
            }
        } else {
            getWindow().getDecorView().setSystemUiVisibility(
                View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                    | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                    | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
            );
        }
    }

    @SuppressWarnings("deprecation")
    public boolean chooseGameFolder() {
        if (!importPhase.compareAndSet(ImportPhase.IDLE, ImportPhase.PICKING)) {
            return false;
        }
        runOnUiThread(() -> {
            Intent picker = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
            picker.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            try {
                startActivityForResult(picker, PICK_GAME_FOLDER);
            } catch (RuntimeException error) {
                importPhase.set(ImportPhase.IDLE);
                Log.e(TAG, "Cannot open the Android folder picker", error);
                nativeImportFailed("The Android folder picker could not be opened.");
            }
        });
        return true;
    }

    public boolean cancelGameImport() {
        ImportPhase phase = importPhase.get();
        while (phase == ImportPhase.PICKING || phase == ImportPhase.COPYING) {
            if (importPhase.compareAndSet(phase, ImportPhase.CANCELLED)) {
                return true;
            }
            phase = importPhase.get();
        }
        return false;
    }

    public void setGameInputSecret(boolean secret) {
        int inputType = InputType.TYPE_CLASS_TEXT
                | (secret ? InputType.TYPE_TEXT_VARIATION_PASSWORD : InputType.TYPE_TEXT_VARIATION_NORMAL);
        runOnUiThread(() -> setImeEditorInfoFields(
                inputType, EditorInfo.IME_ACTION_DONE, EditorInfo.IME_FLAG_NO_EXTRACT_UI));
    }

    @Override
    @SuppressWarnings("deprecation")
    protected void onActivityResult(int request, int result, Intent selection) {
        super.onActivityResult(request, result, selection);
        if (request != PICK_GAME_FOLDER) {
            return;
        }
        Uri folder = selection == null ? null : selection.getData();
        if (result != RESULT_OK || folder == null
                || !importPhase.compareAndSet(ImportPhase.PICKING, ImportPhase.COPYING)) {
            importPhase.set(ImportPhase.IDLE);
            nativeImportCancelled();
            return;
        }
        new Thread(() -> copyGameFolder(folder), "JIMAO game data import").start();
    }

    private void copyGameFolder(Uri folder) {
        Path copied = null;
        boolean registered = false;
        try {
            nativeImportStarted();
            Path root = getFilesDir().toPath().resolve("game-data");
            Files.createDirectories(root);
            copied = Files.createTempDirectory(root, "library-");
            ImportJob job = new ImportJob();
            job.copyChildren(folder, DocumentsContract.getTreeDocumentId(folder), copied, 0);
            if (!importPhase.compareAndSet(ImportPhase.COPYING, ImportPhase.VALIDATING)) {
                throw new ImportCancelled();
            }
            nativeImportProgress(job.bytes);
            registered = nativeImportDone(copied.toString());
        } catch (ImportCancelled error) {
            nativeImportCancelled();
        } catch (IOException | RuntimeException error) {
            Log.e(TAG, "Game data import failed", error);
            String reason = error.getMessage();
            nativeImportFailed(reason == null ? "Could not copy the selected game folder." : reason);
        } finally {
            if (!registered && copied != null) {
                deleteStagingTree(copied.toFile());
            }
            importPhase.set(ImportPhase.IDLE);
        }
    }

    private static void deleteStagingTree(File path) {
        File[] entries = path.listFiles();
        if (entries != null) {
            for (File entry : entries) {
                deleteStagingTree(entry);
            }
        }
        if (!path.delete() && path.exists()) {
            Log.w(TAG, "Could not remove a temporary import file");
        }
    }

    private static final class ImportCancelled extends IOException { }

    private final class ImportJob {
        private long bytes;
        private long lastNotification;
        private final byte[] buffer = new byte[128 * 1024];

        private void checkCancelled() throws ImportCancelled {
            if (importPhase.get() == ImportPhase.CANCELLED) {
                throw new ImportCancelled();
            }
        }

        private void copyChildren(Uri tree, String directory, Path output, int depth) throws IOException {
            checkCancelled();
            if (depth > 24) {
                throw new IOException("The selected folder is nested too deeply.");
            }
            Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, directory);
            try (Cursor cursor = getContentResolver().query(children, DOCUMENT_COLUMNS, null, null, null)) {
                if (cursor == null) {
                    throw new IOException("The selected folder could not be read.");
                }
                while (cursor.moveToNext()) {
                    checkCancelled();
                    String id = cursor.getString(0);
                    String name = cursor.getString(1);
                    if (name == null || name.isEmpty() || name.equals(".") || name.equals("..")
                            || name.indexOf('/') >= 0 || name.indexOf('\\') >= 0) {
                        throw new IOException("The selected folder contains an invalid file name.");
                    }
                    Path target = output.resolve(name);
                    if (DocumentsContract.Document.MIME_TYPE_DIR.equals(cursor.getString(2))) {
                        Files.createDirectory(target);
                        copyChildren(tree, id, target, depth + 1);
                    } else {
                        copyDocument(DocumentsContract.buildDocumentUriUsingTree(tree, id), target);
                    }
                }
            }
        }

        private void copyDocument(Uri document, Path target) throws IOException {
            try (InputStream source = getContentResolver().openInputStream(document);
                 OutputStream destination = Files.newOutputStream(target, StandardOpenOption.CREATE_NEW)) {
                if (source == null) {
                    throw new FileNotFoundException("A selected game file could not be opened.");
                }
                int count;
                while ((count = source.read(buffer)) != -1) {
                    checkCancelled();
                    destination.write(buffer, 0, count);
                    bytes += count;
                    long now = SystemClock.uptimeMillis();
                    if (now - lastNotification >= 160) {
                        nativeImportProgress(bytes);
                        lastNotification = now;
                    }
                }
            }
        }
    }
}
