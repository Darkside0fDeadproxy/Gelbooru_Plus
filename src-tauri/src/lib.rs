mod db;
mod gelbooru;
mod downloader;

use axum::{
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Path as AxumPath, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use tauri_plugin_opener::OpenerExt;
use db::{Db, FavoriteRow};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Cursor;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tauri::Manager;
use tower_http::cors::CorsLayer;
use url::Url;
use tauri::plugin::PermissionState;
use tauri_plugin_notification::NotificationExt;

#[derive(Clone)]
struct AppState {
    db: Arc<Db>,
    client: reqwest::Client,
    app_handle: tauri::AppHandle,
    downloader: downloader::DownloadManager,
}

struct AppPort(u16);

#[tauri::command]
fn get_api_base(port: tauri::State<'_, AppPort>) -> String {
    format!("http://127.0.0.1:{}", port.0)
}

#[tauri::command]
fn export_backup(app: tauri::AppHandle, port: tauri::State<'_, AppPort>) -> Result<(), String> {
    let url = format!("http://127.0.0.1:{}/api/backup/export", port.0);
    app.opener()
        .open_url(&url, None::<&str>)
        .map_err(|e| e.to_string())
}

async fn api_backup_export(State(st): State<AppState>) -> Response {
    match st.db.export_backup() {
        Ok(bundle) => match serde_json::to_vec_pretty(&bundle) {
            Ok(json) => Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "application/json")
                .header(
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"gelbooru_backup.json\"",
                )
                .body(Body::from(json))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
            Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        },
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn api_backup_import(State(st): State<AppState>, bytes: Bytes) -> Response {
    if bytes.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "Empty backup file");
    }
    let db = st.db.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<(usize, usize), String> {
        let bundle = if bytes.starts_with(b"SQLite format 3\0") {
            let tmp = std::env::temp_dir().join(format!(
                "gelbooru_import_{}.db",
                chrono::Utc::now().timestamp_millis()
            ));
            std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
            let loaded = Db::read_sqlite_as_bundle(&tmp);
            let _ = std::fs::remove_file(&tmp);
            loaded?
        } else {
            serde_json::from_slice::<db::BackupBundle>(&bytes)
                .map_err(|e| format!("Invalid JSON backup: {e}"))?
        };
        db.merge_backup(bundle)
    })
    .await;

    match res {
        Ok(Ok((added_artists, added_favs))) => Json(json!({
            "ok": true,
            "added_artists": added_artists,
            "added_favorites": added_favs
        }))
        .into_response(),
        Ok(Err(e)) => json_err(StatusCode::BAD_REQUEST, e),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

fn json_err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

async fn api_system_info(State(st): State<AppState>) -> Json<Value> {
    let s = st.db.get_settings();
    Json(json!({
        "user_id": s.user_id,
        "has_api_key": !s.api_key.is_empty(),
        "sharp_enabled": true,
        "poll_minutes": s.poll_minutes
    }))
}

#[derive(Deserialize)]
struct SettingsBody {
    api_key: Option<String>,
    user_id: Option<String>,
    poll_minutes: Option<u64>,
}

async fn api_save_settings(
    State(st): State<AppState>,
    Json(body): Json<SettingsBody>,
) -> Response {
    let current = st.db.get_settings();
    let api_key = body.api_key.unwrap_or(current.api_key);
    let user_id = body.user_id.unwrap_or(current.user_id);
    let poll = body.poll_minutes.unwrap_or(current.poll_minutes);
    match st.db.save_settings(&api_key, &user_id, poll) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn api_proxy(
    State(st): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
    req_headers: HeaderMap,
) -> Response {
    let Some(target) = q.get("url").cloned() else {
        return (StatusCode::BAD_REQUEST, "Missing url").into_response();
    };
    let Ok(parsed) = Url::parse(&target) else {
        return (StatusCode::BAD_REQUEST, "Invalid url").into_response();
    };
    let host = parsed.host_str().unwrap_or_default();
    if !host.ends_with("gelbooru.com") {
        return (StatusCode::FORBIDDEN, "Forbidden domain").into_response();
    }

    let scale = q.get("scale").and_then(|s| s.parse::<f64>().ok());
    let wants_resize = scale.is_some_and(|s| (10.0..100.0).contains(&s));

    let mut req = st
        .client
        .get(&target)
        .header("Referer", "https://gelbooru.com/")
        .header(
            "User-Agent",
            "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36",
        );

    if !wants_resize {
        if let Some(range) = req_headers.get(header::RANGE) {
            req = req.header(header::RANGE, range);
        }
    }

    let upstream = match req.send().await {
        Ok(r) => r,
        Err(e) => return (StatusCode::BAD_GATEWAY, e.to_string()).into_response(),
    };

    let status = StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::OK);
    if !upstream.status().is_success() && status != StatusCode::PARTIAL_CONTENT {
        return status.into_response();
    }

    let ct = upstream
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    let content_len = upstream.content_length().unwrap_or(0);
    let is_static_img = ["image/jpeg", "image/jpg", "image/png", "image/webp", "image/avif"]
        .iter()
        .any(|t| ct.contains(t));

    if wants_resize && is_static_img && content_len <= 40 * 1024 * 1024 {
        let scale_pct = scale.unwrap_or(100.0);
        if let Ok(bytes) = upstream.bytes().await {
            let raw_bytes = bytes.to_vec();
            let ct_clone = ct.clone();
            let resized = tokio::task::spawn_blocking(move || {
                let img = image::load_from_memory(&raw_bytes).ok()?;
                let w = img.width();
                if w <= 1 {
                    return Some((raw_bytes, ct_clone));
                }
                let tw = ((w as f64) * (scale_pct / 100.0)).round().max(1.0) as u32;
                let th = ((img.height() as f64) * (tw as f64 / w as f64))
                    .round()
                    .max(1.0) as u32;
                let out_img = img.resize(tw, th, image::imageops::FilterType::Triangle);
                let mut out = Vec::new();
                if out_img.color().has_alpha() {
                    out_img
                        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
                        .ok()?;
                    Some((out, "image/png".to_string()))
                } else {
                    let rgb = image::DynamicImage::ImageRgb8(out_img.to_rgb8());
                    rgb.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Jpeg)
                        .ok()?;
                    Some((out, "image/jpeg".to_string()))
                }
            })
            .await
            .ok()
            .flatten();

            if let Some((buf, out_ct)) = resized {
                return Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, out_ct)
                    .header(header::CONTENT_LENGTH, buf.len().to_string())
                    .header(header::CACHE_CONTROL, "public, max-age=86400")
                    .body(Body::from(buf))
                    .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
            }
        }
        return StatusCode::BAD_GATEWAY.into_response();
    }

    let mut builder = Response::builder().status(status);
    if !ct.is_empty() {
        builder = builder.header(header::CONTENT_TYPE, ct);
    }
    if let Some(len) = upstream.headers().get(header::CONTENT_LENGTH) {
        builder = builder.header(header::CONTENT_LENGTH, len);
    }
    if let Some(cr) = upstream.headers().get(header::CONTENT_RANGE) {
        builder = builder.header(header::CONTENT_RANGE, cr);
    }
    builder = builder
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "public, max-age=86400");

    builder
        .body(Body::from_stream(upstream.bytes_stream()))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn api_posts(
    State(st): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let tags = q.get("tags").map(|s| s.trim().to_string()).unwrap_or_default();
    let limit = q
        .get("limit")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(40)
        .clamp(1, 100);
    let pid = q
        .get("pid")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0)
        .max(0);

    match gelbooru::fetch_gelbooru_json(
        &st.client,
        &st.db,
        &[
            ("s", "post".into()),
            ("tags", tags),
            ("limit", limit.to_string()),
            ("pid", pid.to_string()),
        ],
    )
    .await
    {
        Ok(data) => {
            let mut posts = gelbooru::extract_array(&data, "post");
            let count = gelbooru::extract_total_count(&data);
            let fav_set = st.db.all_favorite_ids();
            for p in &mut posts {
                let id = gelbooru::as_i64(p.get("id"));
                if let Some(obj) = p.as_object_mut() {
                    obj.insert("is_favorited".into(), Value::Bool(fav_set.contains(&id)));
                }
            }
            Json(json!({ "posts": posts, "count": count, "limit": limit, "pid": pid }))
                .into_response()
        }
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn api_post_detail(
    State(st): State<AppState>,
    AxumPath(id): AxumPath<i64>,
) -> Response {
    let data = match gelbooru::fetch_gelbooru_json(
        &st.client,
        &st.db,
        &[("s", "post".into()), ("id", id.to_string())],
    )
    .await
    {
        Ok(d) => d,
        Err(e) => return json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    };

    let Some(post) = gelbooru::extract_array(&data, "post").into_iter().next() else {
        return json_err(StatusCode::NOT_FOUND, "Post not found");
    };

    let tags_str = gelbooru::as_str(post.get("tags"));
    let tag_list: Vec<String> = tags_str.split_whitespace().map(|s| s.to_string()).collect();
    let tag_meta = gelbooru::resolve_tag_types(&st.client, &st.db, &tag_list).await;

    let mut categorized: Vec<Value> = tag_list
        .iter()
        .map(|name| {
            let meta = tag_meta.get(name);
            let ty = meta.map(|m| m.tag_type).unwrap_or(0);
            let cnt = meta.map(|m| m.count).unwrap_or(0);
            json!({ "name": name, "type": ty, "count": cnt })
        })
        .collect();

    let order = |ty: i64| match ty {
        1 => 1,
        4 => 2,
        3 => 3,
        5 => 4,
        _ => 5,
    };
    categorized.sort_by_key(|v| order(gelbooru::as_i64(v.get("type"))));

    let followed = st.db.all_followed_tags();
    let artists: Vec<Value> = categorized
        .iter()
        .filter(|v| gelbooru::as_i64(v.get("type")) == 1)
        .map(|v| {
            let name = gelbooru::as_str(v.get("name"));
            let mut obj = v.clone();
            if let Some(m) = obj.as_object_mut() {
                m.insert("is_followed".into(), Value::Bool(followed.contains(&name)));
            }
            obj
        })
        .collect();

    let fav = st.db.get_favorite(id);
    Json(json!({
        "post": post,
        "tags": categorized,
        "artists": artists,
        "is_favorited": fav.is_some(),
        "favorite_info": fav
    }))
    .into_response()
}

async fn api_following_list(State(st): State<AppState>) -> Response {
    match st.db.list_followed_artists() {
        Ok((artists, total_new)) => {
            Json(json!({ "artists": artists, "total_new": total_new })).into_response()
        }
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct FollowBody {
    tag_name: Option<String>,
}

async fn api_following_add(
    State(st): State<AppState>,
    Json(body): Json<FollowBody>,
) -> Response {
    let tag_name = body.tag_name.unwrap_or_default().trim().to_string();
    if tag_name.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "tag_name is required");
    }
    match gelbooru::sync_artist(&st.client, &st.db, &tag_name, true).await {
        Ok(_) => Json(json!({ "ok": true, "tag_name": tag_name })).into_response(),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn api_following_del(
    State(st): State<AppState>,
    AxumPath(tag): AxumPath<String>,
) -> Response {
    match st.db.unfollow_artist(&tag) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn api_following_seen(
    State(st): State<AppState>,
    AxumPath(tag): AxumPath<String>,
) -> Response {
    match st.db.mark_artist_seen(&tag) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

fn notify_artist_updates(app: &tauri::AppHandle, updates: &[(String, i64)]) {
    if updates.is_empty() {
        return;
    }
    let body = updates
        .iter()
        .take(5)
        .map(|(tag, n)| format!("{} (+{} new)", tag.replace('_', " "), n))
        .collect::<Vec<_>>()
        .join(", ");
    let _ = app
        .notification()
        .builder()
        .title("New Illustrations from Followed Artists!")
        .body(&body)
        .show();
}

async fn api_test_notification(State(st): State<AppState>) -> Json<Value> {
    let res = st
        .app_handle
        .notification()
        .builder()
        .title("Gelbooru+ Notifications Ready")
        .body("You will be notified when followed artists upload new illustrations.")
        .show();
    Json(json!({ "ok": res.is_ok() }))
}

async fn api_following_check(State(st): State<AppState>) -> Json<Value> {
    let (checked, updates) = gelbooru::run_following_update_check(&st.client, &st.db).await;
    notify_artist_updates(&st.app_handle, &updates);
    Json(json!({ "ok": true, "checked": checked, "updated": updates.len() }))
}

    #[derive(Deserialize)]
struct DownloadItemsBody {
    items: Vec<downloader::DownloadItem>,
    label: Option<String>,
}

async fn api_download_items(
    State(st): State<AppState>,
    Json(body): Json<DownloadItemsBody>,
) -> Response {
    let label = body
        .label
        .unwrap_or_else(|| format!("Selected ({})", body.items.len()));
    match st
        .downloader
        .start_items(st.app_handle.clone(), st.client.clone(), body.items, label)
    {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => json_err(StatusCode::CONFLICT, e),
    }
}

#[derive(Deserialize)]
struct DownloadArtistBody {
    tag_name: String,
}

async fn api_download_artist(
    State(st): State<AppState>,
    Json(body): Json<DownloadArtistBody>,
) -> Response {
    match st.downloader.start_artist_bulk(
        st.app_handle.clone(),
        st.db.clone(),
        st.client.clone(),
        body.tag_name,
    ) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => json_err(StatusCode::CONFLICT, e),
    }
}

async fn api_download_status(State(st): State<AppState>) -> Json<Value> {
    Json(json!(st.downloader.get_status()))
}

async fn api_download_cancel(State(st): State<AppState>) -> Json<Value> {
    st.downloader.cancel();
    Json(json!({ "ok": true }))
}

async fn api_download_dismiss(State(st): State<AppState>) -> Json<Value> {
    st.downloader.dismiss();
    Json(json!({ "ok": true }))
}

async fn api_favorites_list(
    State(st): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let search = q.get("q").map(|s| s.trim()).unwrap_or("");
    let artist = q.get("artist").map(|s| s.trim()).unwrap_or("");
    let collection = q.get("collection").map(|s| s.trim()).unwrap_or("");
    let sort = q.get("sort").map(|s| s.as_str()).unwrap_or("favorited_desc");

    match st.db.list_favorites(search, artist, collection, sort) {
        Ok((favorites, facets)) => {
            Json(json!({ "favorites": favorites, "facets": facets })).into_response()
        }
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct SaveFavBody {
    post: Option<Value>,
    collection_name: Option<String>,
    note: Option<String>,
}

async fn api_favorites_save(
    State(st): State<AppState>,
    Json(body): Json<SaveFavBody>,
) -> Response {
    let Some(post) = body.post else {
        return json_err(StatusCode::BAD_REQUEST, "Invalid post data");
    };
    let post_id = gelbooru::as_i64(post.get("id"));
    if post_id <= 0 {
        return json_err(StatusCode::BAD_REQUEST, "Invalid post id");
    }

    let tags_str = gelbooru::as_str(post.get("tags"));
    let tag_list: Vec<String> = tags_str.split_whitespace().map(|s| s.to_string()).collect();
    let tag_meta = gelbooru::resolve_tag_types(&st.client, &st.db, &tag_list).await;
    let join_type = |ty: i32| -> String {
        tag_list
            .iter()
            .filter(|t| tag_meta.get(*t).is_some_and(|m| m.tag_type == ty))
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")
    };

    let col_name = body
        .collection_name
        .unwrap_or_else(|| "Uncategorized".into())
        .trim()
        .to_string();
    let row = FavoriteRow {
        post_id,
        preview_url: gelbooru::as_str(post.get("preview_url")),
        sample_url: gelbooru::as_str(post.get("sample_url")),
        file_url: gelbooru::as_str(post.get("file_url")),
        width: gelbooru::as_i64(post.get("width")),
        height: gelbooru::as_i64(post.get("height")),
        rating: gelbooru::as_str(post.get("rating")),
        source: gelbooru::as_str(post.get("source")),
        all_tags: tags_str,
        artist_tags: join_type(1),
        character_tags: join_type(4),
        copyright_tags: join_type(3),
        collection_name: if col_name.is_empty() {
            "Uncategorized".into()
        } else {
            col_name
        },
        note: body.note.unwrap_or_default(),
        posted_at: gelbooru::as_str(post.get("created_at")),
        favorited_at: None,
    };

    match st.db.upsert_favorite(&row, None, false) {
        Ok(_) => Json(json!({ "ok": true })).into_response(),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn api_favorites_del(
    State(st): State<AppState>,
    AxumPath(id): AxumPath<i64>,
) -> Response {
    match st.db.delete_favorite(id) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn api_account_favorites(
    State(st): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let settings = st.db.get_settings();
    let target_uid = q
        .get("target_user_id")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(settings.user_id);

    if target_uid.is_empty() {
        return json_err(
            StatusCode::BAD_REQUEST,
            "User ID is not configured yet. Open Settings to enter your Gelbooru User ID.",
        );
    }

    let limit = q
        .get("limit")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(40)
        .clamp(1, 100);
    let pid = q
        .get("pid")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0)
        .max(0);
    let before_id = q.get("before_id").and_then(|s| s.parse::<i64>().ok());

    match gelbooru::fetch_account_favorites_page(
        &st.client,
        &st.db,
        &target_uid,
        limit,
        pid,
        before_id,
    )
    .await
    {
        Ok((posts, count)) => Json(json!({
            "posts": posts,
            "count": count,
            "target_user_id": target_uid,
            "limit": limit,
            "pid": pid,
            "before_id": before_id
        }))
        .into_response(),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct ImportFavBody {
    target_user_id: Option<String>,
}

async fn api_account_import(
    State(st): State<AppState>,
    Json(body): Json<ImportFavBody>,
) -> Response {
    let settings = st.db.get_settings();
    let target_uid = body
        .target_user_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(settings.user_id);

    if target_uid.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "User ID not found");
    }

    match gelbooru::import_account_favorites(&st.client, &st.db, &target_uid).await {
        Ok((imported, skipped)) => {
            Json(json!({ "ok": true, "imported": imported, "skipped": skipped })).into_response()
        }
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = dotenvy::dotenv();

    let preferred_port = std::env::var("PORT")
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(8000);

    let std_listener = TcpListener::bind(("127.0.0.1", preferred_port))
        .or_else(|_| TcpListener::bind(("127.0.0.1", 0)))
        .expect("Failed to bind local API server port");
    std_listener
        .set_nonblocking(true)
        .expect("Failed to set non-blocking socket");
    let bound_port = std_listener.local_addr().unwrap().port();

    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppPort(bound_port))
        .invoke_handler(tauri::generate_handler![get_api_base, export_backup])
        .setup(move |app| {
            if let Ok(PermissionState::Prompt) = app.notification().permission_state() {
                let _ = app.notification().request_permission();
            }

            let db_path = if PathBuf::from("local_booru.db").exists() {
                PathBuf::from("local_booru.db")
            } else {
                let dir = app.path().app_data_dir()?;
                std::fs::create_dir_all(&dir)?;
                dir.join("local_booru.db")
            };

            let db = Arc::new(Db::open(&db_path).expect("Failed to open SQLite database"));
            let env_key = std::env::var("GELBOORU_API_KEY").unwrap_or_default();
            let env_uid = std::env::var("GELBOORU_USER_ID").unwrap_or_default();
            let env_poll = std::env::var("POLL_INTERVAL_MINUTES")
                .ok()
                .and_then(|s| s.parse::<u64>().ok());
            db.seed_env_if_empty(&env_key, &env_uid, env_poll);

            let client = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(15))
                .read_timeout(Duration::from_secs(45))
                .build()
                .expect("Failed to build HTTP client");

            let state = AppState {
                db: db.clone(),
                client: client.clone(),
                app_handle: app.handle().clone(),
                downloader: downloader::DownloadManager::new(),
            };

            let router = Router::new()
                .route("/api/system/info", get(api_system_info))
                .route("/api/system/settings", post(api_save_settings))
                .route("/api/system/test-notification", post(api_test_notification))
                .route("/api/proxy", get(api_proxy))
                .route("/api/posts", get(api_posts))
                .route("/api/posts/{id}", get(api_post_detail))
                .route(
                    "/api/following",
                    get(api_following_list).post(api_following_add),
                )
                .route("/api/following/check-updates", post(api_following_check))
                .route("/api/following/{tag}", delete(api_following_del))
                .route("/api/following/{tag}/seen", post(api_following_seen))
                .route(
                    "/api/favorites",
                    get(api_favorites_list).post(api_favorites_save),
                )
                .route("/api/favorites/{id}", delete(api_favorites_del))
                .route("/api/account/favorites", get(api_account_favorites))
                .route("/api/account/import-favorites", post(api_account_import))
                .route("/api/backup/export", get(api_backup_export))
                .route("/api/backup/import", post(api_backup_import))
                .route("/api/download/items", post(api_download_items))
                .route("/api/download/artist", post(api_download_artist))
                .route("/api/download/status", get(api_download_status))
                .route("/api/download/cancel", post(api_download_cancel))
                .route("/api/download/dismiss", post(api_download_dismiss))
                .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
                .layer(CorsLayer::permissive())
                .with_state(state);

            tauri::async_runtime::spawn(async move {
                let listener = tokio::net::TcpListener::from_std(std_listener)
                    .expect("Failed to convert TcpListener");
                let _ = axum::serve(listener, router).await;
            });

            let poll_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    let mins = db.get_settings().poll_minutes.max(1);
                    tokio::time::sleep(Duration::from_secs(mins * 60)).await;
                    let (_, updates) = gelbooru::run_following_update_check(&client, &db).await;
                    notify_artist_updates(&poll_handle, &updates);
                }
            });

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
