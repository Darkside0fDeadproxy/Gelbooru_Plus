use crate::db::Db;
use crate::gelbooru;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri_plugin_notification::NotificationExt;
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone, Deserialize)]
pub struct DownloadItem {
    pub id: i64,
    #[serde(default)]
    pub file_url: String,
    #[serde(default)]
    pub sample_url: String,
    #[serde(default)]
    pub artist: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct DownloadStatus {
    pub active: bool,
    pub label: String,
    pub total: usize,
    pub completed: usize,
    pub skipped: usize,
    pub failed: usize,
    pub in_progress: usize,
    pub last_error: String,
    pub cancelled: bool,
    pub done: bool,
}

#[derive(Clone)]
pub struct DownloadManager {
    status: Arc<Mutex<DownloadStatus>>,
    cancel_flag: Arc<AtomicBool>,
}

impl DownloadManager {
    pub fn new() -> Self {
        Self {
            status: Arc::new(Mutex::new(DownloadStatus::default())),
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn get_status(&self) -> DownloadStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }

    pub fn dismiss(&self) {
        if let Ok(mut s) = self.status.lock() {
            if !s.active {
                *s = DownloadStatus::default();
            }
        }
    }

    pub fn start_items(
        &self,
        app: tauri::AppHandle,
        client: reqwest::Client,
        items: Vec<DownloadItem>,
        label: String,
    ) -> Result<(), String> {
        if items.is_empty() {
            return Err("No items to download".into());
        }
        {
            let mut s = self.status.lock().map_err(|e| e.to_string())?;
            if s.active {
                return Err("A download job is already running".into());
            }
            *s = DownloadStatus {
                active: true,
                label: label.clone(),
                total: items.len(),
                ..Default::default()
            };
        }
        self.cancel_flag.store(false, Ordering::Relaxed);

        let status = self.status.clone();
        let cancel = self.cancel_flag.clone();
        tauri::async_runtime::spawn(async move {
            run_parallel_downloads(client, items, status.clone(), cancel.clone()).await;
            finish_job(&app, &status, &cancel);
        });
        Ok(())
    }

    pub fn start_artist_bulk(
        &self,
        app: tauri::AppHandle,
        db: Arc<Db>,
        client: reqwest::Client,
        tag_name: String,
    ) -> Result<(), String> {
        let tag = tag_name.trim().to_string();
        if tag.is_empty() {
            return Err("Artist tag is required".into());
        }
        {
            let mut s = self.status.lock().map_err(|e| e.to_string())?;
            if s.active {
                return Err("A download job is already running".into());
            }
            *s = DownloadStatus {
                active: true,
                label: format!("Scanning {}...", tag.replace('_', " ")),
                ..Default::default()
            };
        }
        self.cancel_flag.store(false, Ordering::Relaxed);

        let status = self.status.clone();
        let cancel = self.cancel_flag.clone();
        let clean_artist = clean_sub(&tag);

        tauri::async_runtime::spawn(async move {
            let mut collected: Vec<DownloadItem> = Vec::new();
            let mut before_id: Option<i64> = None;

            for _ in 0..300 {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let query = match before_id {
                    Some(bid) => format!("{tag} sort:id:desc id:<{bid}"),
                    None => format!("{tag} sort:id:desc"),
                };
                let Ok(data) = gelbooru::fetch_gelbooru_json(
                    &client,
                    &db,
                    &[
                        ("s", "post".into()),
                        ("tags", query),
                        ("limit", "100".into()),
                        ("pid", "0".into()),
                    ],
                )
                .await
                else {
                    if let Ok(mut s) = status.lock() {
                        s.last_error = "Failed while fetching artist post list".into();
                    }
                    break;
                };

                let posts = gelbooru::extract_array(&data, "post");
                if posts.is_empty() {
                    break;
                }
                let count = posts.len();
                let mut min_id = i64::MAX;
                for p in posts {
                    let id = gelbooru::as_i64(p.get("id"));
                    if id > 0 && id < min_id {
                        min_id = id;
                    }
                    let file_url = gelbooru::as_str(p.get("file_url"));
                    let sample_url = gelbooru::as_str(p.get("sample_url"));
                    if !file_url.is_empty() || !sample_url.is_empty() {
                        collected.push(DownloadItem {
                            id,
                            file_url,
                            sample_url,
                            artist: clean_artist.clone(),
                        });
                    }
                }
                if let Ok(mut s) = status.lock() {
                    s.total = collected.len();
                    s.label = format!("Found {} posts ({})", collected.len(), tag.replace('_', " "));
                }
                if count < 100 || min_id == i64::MAX || before_id.is_some_and(|b| min_id >= b) {
                    break;
                }
                before_id = Some(min_id);
                tokio::time::sleep(Duration::from_millis(200)).await;
            }

            if !cancel.load(Ordering::Relaxed) && !collected.is_empty() {
                if let Ok(mut s) = status.lock() {
                    s.total = collected.len();
                    s.label = format!("Downloading {}", tag.replace('_', " "));
                }
                run_parallel_downloads(client, collected, status.clone(), cancel.clone()).await;
            }
            finish_job(&app, &status, &cancel);
        });
        Ok(())
    }
}

fn finish_job(
    app: &tauri::AppHandle,
    status: &Arc<Mutex<DownloadStatus>>,
    cancel: &Arc<AtomicBool>,
) {
    let summary = if let Ok(mut s) = status.lock() {
        s.active = false;
        s.done = true;
        s.in_progress = 0;
        s.cancelled = cancel.load(Ordering::Relaxed);
        if s.cancelled {
            Some((
                "Download Cancelled".to_string(),
                format!("Saved {}, skipped {}, failed {}", s.completed, s.skipped, s.failed),
            ))
        } else if s.total > 0 {
            Some((
                "Download Complete".to_string(),
                format!("Saved {}, skipped {}, failed {}", s.completed, s.skipped, s.failed),
            ))
        } else {
            None
        }
    } else {
        None
    };

    if let Some((title, body)) = summary {
        let _ = app.notification().builder().title(title).body(body).show();
    }
}

enum SaveOutcome {
    Saved,
    Skipped,
    Cancelled,
}

async fn run_parallel_downloads(
    client: reqwest::Client,
    items: Vec<DownloadItem>,
    status: Arc<Mutex<DownloadStatus>>,
    cancel: Arc<AtomicBool>,
) {
    futures_util::stream::iter(items)
        .for_each_concurrent(4, |item| {
            let client = client.clone();
            let status = status.clone();
            let cancel = cancel.clone();
            async move {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                if let Ok(mut s) = status.lock() {
                    s.in_progress += 1;
                }
                let res = download_one(&client, &item, &cancel).await;
                if let Ok(mut s) = status.lock() {
                    s.in_progress = s.in_progress.saturating_sub(1);
                    match res {
                        Ok(SaveOutcome::Saved) => s.completed += 1,
                        Ok(SaveOutcome::Skipped) => s.skipped += 1,
                        Ok(SaveOutcome::Cancelled) => {}
                        Err(e) => {
                            s.failed += 1;
                            s.last_error = e;
                        }
                    }
                }
            }
        })
        .await;
}

async fn download_one(
    client: &reqwest::Client,
    item: &DownloadItem,
    cancel: &AtomicBool,
) -> Result<SaveOutcome, String> {
    let url = if !item.file_url.is_empty() {
        &item.file_url
    } else if !item.sample_url.is_empty() {
        &item.sample_url
    } else {
        return Err(format!("Post #{} has no media URL", item.id));
    };

    let (ext, mime) = guess_ext_and_mime(url);
    let is_video = mime.starts_with("video/");
    let file_name = format!("{}.{}", item.id, ext);
    let sub = clean_sub(&item.artist);

    if already_saved(&file_name, is_video, &sub).await {
        return Ok(SaveOutcome::Skipped);
    }
    if cancel.load(Ordering::Relaxed) {
        return Ok(SaveOutcome::Cancelled);
    }

    let upstream = client
        .get(url)
        .header("Referer", "https://gelbooru.com/")
        .header(
            "User-Agent",
            "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36",
        )
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !upstream.status().is_success() {
        return Err(format!("HTTP {} on #{}", upstream.status(), item.id));
    }

    let tmp_path = std::env::temp_dir().join(format!("gb_dl_{}_{}", item.id, file_name));
    let mut file = tokio::fs::File::create(&tmp_path)
        .await
        .map_err(|e| e.to_string())?;
    let mut stream = upstream.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
        if cancel.load(Ordering::Relaxed) {
            drop(file);
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Ok(SaveOutcome::Cancelled);
        }
        let chunk = chunk_res.map_err(|e| {
            use std::error::Error;
            match e.source() {
                Some(src) => format!("{e}: {src}"),
                None => e.to_string(),
            }
        })?;
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
    }
    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);

    save_temp_file(tmp_path, file_name, mime.to_string(), sub).await
}

fn clean_sub(raw: &str) -> String {
    let first = raw.split_whitespace().next().unwrap_or("");
    let cleaned: String = first
        .chars()
        .take(64)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned == "_" {
        String::new()
    } else {
        cleaned
    }
}

fn guess_ext_and_mime(url: &str) -> (&'static str, &'static str) {
    let clean = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    if clean.ends_with(".png") {
        ("png", "image/png")
    } else if clean.ends_with(".webp") {
        ("webp", "image/webp")
    } else if clean.ends_with(".gif") {
        ("gif", "image/gif")
    } else if clean.ends_with(".mp4") {
        ("mp4", "video/mp4")
    } else if clean.ends_with(".webm") {
        ("webm", "video/webm")
    } else {
        ("jpg", "image/jpeg")
    }
}

#[cfg(not(target_os = "android"))]
fn desktop_target_path(file_name: &str, is_video: bool, sub: &str) -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut dir = home
        .join(if is_video { "Videos" } else { "Pictures" })
        .join("GelbooruPlus");
    if !sub.is_empty() {
        dir = dir.join(sub);
    }
    dir.join(file_name)
}

async fn already_saved(file_name: &str, is_video: bool, sub: &str) -> bool {
    #[cfg(not(target_os = "android"))]
    {
        desktop_target_path(file_name, is_video, sub).exists()
    }
    #[cfg(target_os = "android")]
    {
        let f = file_name.to_string();
        let s = sub.to_string();
        tokio::task::spawn_blocking(move || android_exists_in_gallery(&f, is_video, &s))
            .await
            .unwrap_or(false)
    }
}

async fn save_temp_file(
    tmp_path: PathBuf,
    file_name: String,
    mime: String,
    sub: String,
) -> Result<SaveOutcome, String> {
    #[cfg(not(target_os = "android"))]
    {
        let is_video = mime.starts_with("video/");
        let dst = desktop_target_path(&file_name, is_video, &sub);
        if dst.exists() {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Ok(SaveOutcome::Skipped);
        }
        if let Some(parent) = dst.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| e.to_string())?;
        }
        if tokio::fs::rename(&tmp_path, &dst).await.is_err() {
            tokio::fs::copy(&tmp_path, &dst)
                .await
                .map_err(|e| e.to_string())?;
            let _ = tokio::fs::remove_file(&tmp_path).await;
        }
        Ok(SaveOutcome::Saved)
    }
    #[cfg(target_os = "android")]
    {
        let src_str = tmp_path.to_string_lossy().to_string();
        tokio::task::spawn_blocking(move || {
            let res = android_save_to_gallery(&src_str, &file_name, &mime, &sub)?;
            match res.as_str() {
                "SAVED" => Ok(SaveOutcome::Saved),
                "SKIPPED" => Ok(SaveOutcome::Skipped),
                other => Err(other.strip_prefix("ERR:").unwrap_or(other).to_string()),
            }
        })
        .await
        .map_err(|e| e.to_string())?
    }
}

#[cfg(target_os = "android")]
fn android_exists_in_gallery(file_name: &str, is_video: bool, sub: &str) -> bool {
    let ctx_info = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx_info.vm().cast()) };
    let ctx_ptr = ctx_info.context();
    vm.attach_current_thread(|env| -> jni::errors::Result<bool> {
        let ctx_obj = std::mem::ManuallyDrop::new(unsafe {
            jni::objects::JObject::from_raw(env, ctx_ptr.cast())
        });
        let loader = env
            .call_method(
                &*ctx_obj,
                jni::jni_str!("getClassLoader"),
                jni::jni_sig!("()Ljava/lang/ClassLoader;"),
                &[],
            )?
            .l()?;
        let cls_name = env.new_string("com.gelbooruplus.app.MediaSaver")?;
        let cls_obj = env
            .call_method(
                &loader,
                jni::jni_str!("loadClass"),
                jni::jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
                &[jni::objects::JValue::Object(&cls_name)],
            )?
            .l()?;
        let cls = jni::objects::JClass::cast_local(env, cls_obj)?;
        let j_file = env.new_string(file_name)?;
        let j_sub = env.new_string(sub)?;
        let val = env.call_static_method(
            cls,
            jni::jni_str!("existsInGallery"),
            jni::jni_sig!("(Landroid/content/Context;Ljava/lang/String;ZLjava/lang/String;)Z"),
            &[
                jni::objects::JValue::Object(&*ctx_obj),
                jni::objects::JValue::Object(&j_file),
                jni::objects::JValue::Bool(is_video),
                jni::objects::JValue::Object(&j_sub),
            ],
        )?;
        Ok(matches!(val, jni::objects::JValueOwned::Bool(true)))
    })
    .unwrap_or(false)
}

#[cfg(target_os = "android")]
fn android_save_to_gallery(
    src_path: &str,
    file_name: &str,
    mime: &str,
    sub: &str,
) -> Result<String, String> {
    let ctx_info = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx_info.vm().cast()) };
    let ctx_ptr = ctx_info.context();
    vm.attach_current_thread(|env| -> jni::errors::Result<String> {
        let ctx_obj = std::mem::ManuallyDrop::new(unsafe {
            jni::objects::JObject::from_raw(env, ctx_ptr.cast())
        });
        let loader = env
            .call_method(
                &*ctx_obj,
                jni::jni_str!("getClassLoader"),
                jni::jni_sig!("()Ljava/lang/ClassLoader;"),
                &[],
            )?
            .l()?;
        let cls_name = env.new_string("com.gelbooruplus.app.MediaSaver")?;
        let cls_obj = env
            .call_method(
                &loader,
                jni::jni_str!("loadClass"),
                jni::jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
                &[jni::objects::JValue::Object(&cls_name)],
            )?
            .l()?;
        let cls = jni::objects::JClass::cast_local(env, cls_obj)?;
        let j_src = env.new_string(src_path)?;
        let j_file = env.new_string(file_name)?;
        let j_mime = env.new_string(mime)?;
        let j_sub = env.new_string(sub)?;
        let res_obj = env
            .call_static_method(
                cls,
                jni::jni_str!("saveFileToGallery"),
                jni::jni_sig!("(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                &[
                    jni::objects::JValue::Object(&*ctx_obj),
                    jni::objects::JValue::Object(&j_src),
                    jni::objects::JValue::Object(&j_file),
                    jni::objects::JValue::Object(&j_mime),
                    jni::objects::JValue::Object(&j_sub),
                ],
            )?
            .l()?;
        if res_obj.is_null() {
            return Ok("ERR:Null response from MediaSaver".into());
        }
        let jstr = unsafe { jni::objects::JString::from_raw(env, res_obj.into_raw()) };
        jstr.try_to_string(env)
    })
    .map_err(|e| e.to_string())
}
