# Gelbooru+

An unofficial, lightweight cross-platform **Gelbooru** client built with **Tauri v2** and a **Rust** backend. It runs on desktop (Linux/Windows/macOS) and Android while keeping your favorites, tag cache, and followed artists stored locally in SQLite.

> **Disclaimer:** This is an independent, unofficial third-party client created for personal use. It is not affiliated with, endorsed by, or sponsored by Gelbooru. All artwork and media belong to their respective creators and hosts. The Gelbooru "G" mascot logo belongs to its respective owner.

## Features

- **Posts Browser**
  - Tag search and rating filter (`All`, `General`, `Sensitive`, `Questionable`, `Explicit`).
  - Configurable posts per page (`20`–`100`), **Infinite Scroll** or manual pagination, and jump-to-page.
  - **Multi-Select mode** (`Select` / `All` / `Download`) to queue multiple illustrations at once.
- **Post Detail Viewer**
  - Resolution modes: `Sample`, `25%`, `50%`, `75%`, and `100% Original` (with an **Always Original** toggle).
  - Click-to-zoom for images and native range-streaming playback for GIF / MP4 / WebM media.
  - Categorized colored tags (`Artist`, `Character`, `Copyright`, `Metadata`, `General`) with SQLite caching.
  - Previous/Next navigation, quick artist follow, favorite organizer, **original-quality Download** button, and metadata statistics.
- **Parallel Download Manager (BooruNav-Style)**
  - **4 concurrent downloads** with chunked streaming to temp storage (low RAM usage even for large videos).
  - **3 download modes:** single post, multi-selected posts, or bulk **Download All** for an entire artist/tag using cursor pagination (`id:<beforeId`, no deep-pagination limit).
  - Automatically skips already-downloaded files (`<post_id>.<ext>`), shows a live floating progress bar with **Cancel**, and sends an OS notification when finished.
  - Saves directly to **Android Gallery** via `MediaStore` (`Pictures/GelbooruPlus/<artist>/` and `Movies/GelbooruPlus/<artist>/`) without extra storage permissions, or `~/Pictures/GelbooruPlus/` & `~/Videos/GelbooruPlus/` on desktop.
- **Following Artists (Pixiv-Style)**
  - Preview strips showing the latest 5 works per followed artist with unread illustration counters.
  - Manual **Check Updates** button, configurable background auto-polling, and one-tap **Download All**.
  - Native desktop & Android **OS notifications** when followed artists upload new illustrations (`tauri-plugin-notification`).
- **Favorites Organizer & Account Sync**
  - **Organized Local:** Save favorites locally with custom collection names, personal notes, artist/collection filters, keyword search, and sorting.
  - **Gelbooru Account:** Browse your account favorites with cursor pagination (`id:<beforeId`) and one-click **Import All Account Favorites to Local**.
- **Backup & Smart Merge (PC ↔ Phone)**
  - **Export Backup (`.json`):** Downloads `gelbooru_backup.json` containing followed artists, favorites, and tag cache (**API key is excluded** for safety).
  - **Import & Merge (`.json` / `.db`):** Merge backups or an existing `local_booru.db` without wiping local entries, keeping custom collections, notes, and newest post progress.
- **In-App Settings (No Hardcoded Secrets)**
  - Configure `API Key`, `User ID`, and polling interval directly in the **Settings** modal (stored locally in SQLite), plus a **Test Notification** button.
  - Optional `.env` auto-seeding on desktop builds.

## Tech Stack

- **Shell & Mobile:** Tauri v2 (Android & Desktop)
- **Backend:** Rust (`axum`, `tokio`, `reqwest` with `rustls`, `rusqlite` bundled SQLite, `image`, `futures-util`, `tower-http`, `dotenvy`)
- **Android Bridge:** `jni` + `ndk-context` + `MediaSaver.java` (`MediaStore`)
- **Frontend:** Vanilla HTML/JS + Tailwind CSS

## Configuration

1. Install and launch **Gelbooru+**.
2. Open **Settings** in the top navigation bar.
3. Enter your **Gelbooru API Key**, **Gelbooru User ID**, and preferred **Auto-Polling Interval** (minutes).
4. Click **Save Settings**, and optionally tap **Test Notification** to verify OS notification permissions.

### Moving Data Between PC and Phone

- **PC → Phone (existing DB):** Copy your `local_booru.db` to the phone, open **Settings**, tap **Import & Merge (.json / .db)**, and select it.
- **Two-way sync:** Use **Export Backup (.json)** to save `gelbooru_backup.json` to your `Downloads` folder, transfer it, then use **Import & Merge** on the other device—new artists and favorites are merged automatically without duplicates.

### Optional Desktop `.env`

When running locally on desktop, place a `.env` file in the project root to seed empty settings on first launch:

```env
PORT=8000
GELBOORU_API_KEY=your_api_key_here
GELBOORU_USER_ID=your_user_id_here
POLL_INTERVAL_MINUTES=15
```

> **Security Note:** Never commit `.env` or `*.db` files containing your credentials or personal data to a repository.

## Building

### Android APK (GitHub Actions)

`.github/workflows/android.yml` initializes Tauri Android, generates launcher icons from `icon.svg`, copies `android/MediaSaver.java`, compiles an `arm64` release APK, and signs it for personal sideloading.

1. Go to the **Actions** tab on GitHub.
2. Open the latest successful **Build GelbooruPlus Android APK** run.
3. Download `gelbooru-plus-android-apk` from **Artifacts**, extract it, and install `gelbooru-plus.apk`.

*(Tip: CI generates a temporary debug keystore per run. Use **Export Backup** before uninstalling an older APK, or replace the temporary keystore step with a fixed keystore in GitHub Secrets to update in place.)*

### Desktop (Local)

```bash
cargo install tauri-cli --version "^2" --locked
cargo tauri icon icon.svg
cargo tauri dev
```

If an existing `local_booru.db` is present in the working directory on desktop, Gelbooru+ opens and reuses it directly.

## License

Provided as-is for personal and educational use.
