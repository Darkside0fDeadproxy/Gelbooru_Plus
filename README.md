# Gelbooru+

An unofficial, lightweight cross-platform **Gelbooru** client built with **Tauri v2** and a **Rust** backend. It runs on desktop (Linux/Windows/macOS) and Android while keeping your favorites, tag cache, and followed artists stored locally in SQLite.

> **Disclaimer:** This is an independent, unofficial third-party client created for personal use. It is not affiliated with, endorsed by, or sponsored by Gelbooru. All artwork and media belong to their respective creators and hosts. The Gelbooru "G" mascot logo belongs to its respective owner.

## Features

- **Posts Browser**
  - Tag search and rating filter (`All`, `General`, `Sensitive`, `Questionable`, `Explicit`).
  - Configurable posts per page (`20`–`100`), **Infinite Scroll** or manual pagination, and jump-to-page.
- **Post Detail Viewer**
  - Resolution modes: `Sample`, `25%`, `50%`, `75%`, and `100% Original` (with an **Always Original** toggle).
  - Click-to-zoom for images and native range-streaming playback for GIF / MP4 / WebM media.
  - Categorized colored tags (`Artist`, `Character`, `Copyright`, `Metadata`, `General`) with SQLite caching.
  - Previous/Next navigation, quick artist follow, and metadata statistics.
- **Following Artists (Pixiv-Style)**
  - Preview strips showing the latest 5 works per followed artist with unread illustration counters.
  - Manual **Check Updates** button and configurable background auto-polling.
  - Native desktop & Android **OS notifications** when followed artists upload new illustrations (`tauri-plugin-notification`).
- **Favorites Organizer & Account Sync**
  - **Organized Local:** Save favorites locally with custom collection names, personal notes, artist/collection filters, keyword search, and sorting.
  - **Gelbooru Account:** Browse your Gelbooru account favorites using cursor pagination (`id:<beforeId`) to avoid deep-pagination API limits.
  - One-click **Import All Account Favorites to Local**.
- **In-App Settings (No Hardcoded Secrets)**
  - Configure your `API Key`, `User ID`, and polling interval directly in the app's **Settings** modal (saved locally in SQLite).
  - Optional `.env` auto-seeding on desktop builds.
- **Android Friendly**
  - Built-in local proxy forwards required `Referer` headers and supports gesture Back navigation via browser history.

## Tech Stack

- **Shell & Mobile:** Tauri v2 (Android & Desktop)
- **Backend:** Rust (`axum`, `tokio`, `reqwest` with `rustls`, `rusqlite` bundled SQLite, `image`, `tower-http`, `dotenvy`)
- **Frontend:** Vanilla HTML/JS + Tailwind CSS

## Configuration

1. Install and launch **Gelbooru+**.
2. Open **Settings** in the top navigation bar.
3. Enter your **Gelbooru API Key**, **Gelbooru User ID**, and preferred **Auto-Polling Interval** (minutes).
4. Click **Save Settings**, and optionally tap **Test Notification** to verify OS notification permissions.

### Optional Desktop `.env`

When running locally on desktop, you can place a `.env` file in the project root to seed empty settings on first launch:

```env
PORT=8000
GELBOORU_API_KEY=your_api_key_here
GELBOORU_USER_ID=your_user_id_here
POLL_INTERVAL_MINUTES=15
```

> **Security Note:** Never commit `.env` or `*.db` files containing your credentials or personal data to a public repository.

## Building

### Android APK (GitHub Actions)

This repository includes `.github/workflows/android.yml` to automatically generate launcher icons from `icon.svg`, initialize Tauri Android, compile an `arm64` release APK, and sign it for personal sideloading.

1. Go to the **Actions** tab on GitHub.
2. Open the latest successful **Build GelbooruPlus Android APK** run.
3. Download `gelbooru-plus-android-apk` from **Artifacts**, extract it, and install `gelbooru-plus.apk`.

*(Note: CI generates a temporary debug keystore per run, so uninstall any previous version before installing a newly built APK.)*

### Desktop (Local)

Install Tauri v2 CLI and system prerequisites for your OS, then run:

```bash
cargo install tauri-cli --version "^2" --locked
cargo tauri icon icon.svg
cargo tauri dev
```

If an existing `local_booru.db` is placed in the working directory on desktop, Gelbooru+ will open and reuse it directly.

## License

Provided as-is for personal and educational use.
