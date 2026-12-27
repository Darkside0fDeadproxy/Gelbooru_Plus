use crate::db::{Db, FavoriteRow, PreviewItem, TagMeta};
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use tokio::time::sleep;
use url::Url;

pub fn as_i64(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

pub fn as_str(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

pub fn extract_array(data: &Value, key: &str) -> Vec<Value> {
    match data.get(key) {
        Some(Value::Array(arr)) => arr.clone(),
        Some(obj @ Value::Object(_)) => vec![obj.clone()],
        _ => Vec::new(),
    }
}

pub fn extract_total_count(data: &Value) -> i64 {
    as_i64(data.get("@attributes").and_then(|a| a.get("count")))
}

fn build_gelbooru_url(db: &Db, params: &[(&str, String)]) -> Result<String, String> {
    let settings = db.get_settings();
    let mut url = Url::parse("https://gelbooru.com/index.php").map_err(|e| e.to_string())?;
    {
        let mut qp = url.query_pairs_mut();
        qp.append_pair("page", "dapi");
        qp.append_pair("q", "index");
        qp.append_pair("json", "1");
        if !settings.api_key.is_empty() && !settings.user_id.is_empty() {
            qp.append_pair("api_key", &settings.api_key);
            qp.append_pair("user_id", &settings.user_id);
        }
        for (k, v) in params {
            if !v.is_empty() {
                qp.append_pair(k, v);
            }
        }
    }
    Ok(url.to_string())
}

pub async fn fetch_gelbooru_json(
    client: &reqwest::Client,
    db: &Db,
    params: &[(&str, String)],
) -> Result<Value, String> {
    let url = build_gelbooru_url(db, params)?;
    let res = client
        .get(&url)
        .header("User-Agent", "GelbooruPlusTauri/1.0")
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;

    if !res.status().is_success() {
        return Err(format!("Gelbooru API HTTP {}", res.status()));
    }

    let text = res.text().await.map_err(|e| e.to_string())?;
    serde_json::from_str::<Value>(&text).map_err(|_| {
        let preview: String = text.trim().chars().take(120).collect();
        if preview.is_empty() {
            "Gelbooru returned an empty non-JSON response".to_string()
        } else {
            preview
        }
    })
}

pub async fn resolve_tag_types(
    client: &reqwest::Client,
    db: &Db,
    tag_names: &[String],
) -> HashMap<String, TagMeta> {
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for name in tag_names {
        if !name.is_empty() && seen.insert(name.clone()) {
            unique.push(name.clone());
        }
    }
    if unique.is_empty() {
        return HashMap::new();
    }

    let mut result = db.get_cached_tags(&unique);
    let missing: Vec<String> = unique
        .into_iter()
        .filter(|n| !result.contains_key(n))
        .collect();

    for chunk in missing.chunks(50) {
        let joined = chunk.join(" ");
        if let Ok(data) = fetch_gelbooru_json(
            client,
            db,
            &[
                ("s", "tag".into()),
                ("names", joined),
                ("limit", "100".into()),
            ],
        )
        .await
        {
            let tags = extract_array(&data, "tag");
            let mut to_cache = Vec::with_capacity(tags.len());
            for t in tags {
                let name = as_str(t.get("name"));
                if name.is_empty() {
                    continue;
                }
                let tag_type = as_i64(t.get("type")) as i32;
                let count = as_i64(t.get("count"));
                result.insert(name.clone(), TagMeta { tag_type, count });
                to_cache.push((name, tag_type, count));
            }
            let _ = db.upsert_tag_cache(&to_cache);
        }
    }

    result
}

pub async fn sync_artist(
    client: &reqwest::Client,
    db: &Db,
    tag_name: &str,
    is_initial_follow: bool,
) -> Result<i64, String> {
    let data = fetch_gelbooru_json(
        client,
        db,
        &[
            ("s", "post".into()),
            ("tags", tag_name.to_string()),
            ("limit", "20".into()),
            ("pid", "0".into()),
        ],
    )
    .await?;

    let posts = extract_array(&data, "post");
    let post_ids: Vec<i64> = posts.iter().map(|p| as_i64(p.get("id"))).collect();
    let latest_id = post_ids.iter().copied().max().unwrap_or(0);

    let previews: Vec<PreviewItem> = posts
        .iter()
        .take(5)
        .map(|p| {
            let preview_url = ["preview_url", "sample_url", "file_url"]
                .iter()
                .map(|k| as_str(p.get(*k)))
                .find(|s| !s.is_empty())
                .unwrap_or_default();
            PreviewItem {
                id: as_i64(p.get("id")),
                preview_url,
            }
        })
        .collect();

    let previews_json = serde_json::to_string(&previews).unwrap_or_else(|_| "[]".into());
    db.upsert_followed_sync(tag_name, latest_id, &post_ids, &previews_json, is_initial_follow)
}

pub async fn run_following_update_check(
    client: &reqwest::Client,
    db: &Db,
) -> (usize, Vec<(String, i64)>) {
    let tags = db.list_followed_tag_names();
    if tags.is_empty() {
        return (0, Vec::new());
    }
    let total = tags.len();
    let mut updates = Vec::new();
    for tag in tags {
        if let Ok(newly_uploaded) = sync_artist(client, db, &tag, false).await {
            if newly_uploaded > 0 {
                updates.push((tag, newly_uploaded));
            }
        }
    }
    (total, updates)
}

fn parse_fav_timestamp(added: Option<&Value>) -> String {
    let raw = as_str(added);
    if raw.is_empty() {
        return Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
    }
    if let Ok(secs) = raw.trim().parse::<i64>() {
        if let Some(dt) = DateTime::from_timestamp(secs, 0) {
            return dt.format("%Y-%m-%d %H:%M:%S").to_string();
        }
    }
    raw
}

pub async fn fetch_account_favorites_page(
    client: &reqwest::Client,
    db: &Db,
    target_user_id: &str,
    limit: i64,
    pid: i64,
    before_id: Option<i64>,
) -> Result<(Vec<Value>, i64), String> {
    let tag_query = match before_id {
        Some(bid) => format!("fav:{target_user_id} sort:id:desc id:<{bid}"),
        None => format!("fav:{target_user_id} sort:id:desc"),
    };

    let data = fetch_gelbooru_json(
        client,
        db,
        &[
            ("s", "post".into()),
            ("tags", tag_query),
            ("limit", limit.to_string()),
            ("pid", if before_id.is_some() { "0".into() } else { pid.to_string() }),
        ],
    )
    .await?;

    let mut posts = extract_array(&data, "post");
    let mut total_count = extract_total_count(&data);

    if posts.is_empty() && pid == 0 && before_id.is_none() {
        let fav_data = fetch_gelbooru_json(
            client,
            db,
            &[
                ("s", "favorite".into()),
                ("id", target_user_id.to_string()),
                ("limit", limit.to_string()),
                ("pid", pid.to_string()),
            ],
        )
        .await?;

        let fav_entries = extract_array(&fav_data, "favorite");
        total_count = extract_total_count(&fav_data).max(fav_entries.len() as i64);

        let mut fetched = Vec::new();
        for chunk in fav_entries.chunks(5) {
            for entry in chunk {
                let fav_post_id = as_i64(entry.get("favorite"));
                if fav_post_id > 0 {
                    if let Ok(pd) = fetch_gelbooru_json(
                        client,
                        db,
                        &[("s", "post".into()), ("id", fav_post_id.to_string())],
                    )
                    .await
                    {
                        if let Some(p) = extract_array(&pd, "post").into_iter().next() {
                            fetched.push(p);
                        }
                    }
                }
            }
            sleep(Duration::from_millis(250)).await;
        }
        posts = fetched;
    }

    let fav_set = db.all_favorite_ids();
    for p in &mut posts {
        let id = as_i64(p.get("id"));
        if let Some(obj) = p.as_object_mut() {
            obj.insert("is_favorited".into(), Value::Bool(fav_set.contains(&id)));
        }
    }

    Ok((posts, total_count))
}

pub async fn import_account_favorites(
    client: &reqwest::Client,
    db: &Db,
    target_user_id: &str,
) -> Result<(usize, usize), String> {
    let mut fav_dates: HashMap<i64, String> = HashMap::new();
    for f_pid in 0..=10 {
        let Ok(fav_meta) = fetch_gelbooru_json(
            client,
            db,
            &[
                ("s", "favorite".into()),
                ("id", target_user_id.to_string()),
                ("limit", "100".into()),
                ("pid", f_pid.to_string()),
            ],
        )
        .await
        else {
            break;
        };
        let entries = extract_array(&fav_meta, "favorite");
        if entries.is_empty() {
            break;
        }
        let len = entries.len();
        for e in entries {
            let pid = as_i64(e.get("favorite"));
            if pid > 0 {
                fav_dates.insert(pid, parse_fav_timestamp(e.get("added")));
            }
        }
        if len < 100 {
            break;
        }
        sleep(Duration::from_millis(200)).await;
    }

    let mut imported = 0usize;
    let mut skipped = 0usize;
    let mut before_id: Option<i64> = None;

    for _batch in 0..500 {
        let (posts, _) =
            fetch_account_favorites_page(client, db, target_user_id, 100, 0, before_id).await?;
        if posts.is_empty() {
            break;
        }

        let all_tags: Vec<String> = posts
            .iter()
            .flat_map(|p| {
                as_str(p.get("tags"))
                    .split_whitespace()
                    .map(|s| s.to_string())
                    .collect::<Vec<_>>()
            })
            .collect();
        let tag_meta = resolve_tag_types(client, db, &all_tags).await;

        let mut min_id = i64::MAX;
        let count = posts.len();
        for p in &posts {
            let post_id = as_i64(p.get("id"));
            if post_id > 0 && post_id < min_id {
                min_id = post_id;
            }
            let tags_str = as_str(p.get("tags"));
            let tag_list: Vec<&str> = tags_str.split_whitespace().collect();
            let join_type = |ty: i32| -> String {
                tag_list
                    .iter()
                    .copied()
                    .filter(|t| tag_meta.get(*t).is_some_and(|m| m.tag_type == ty))
                    .collect::<Vec<_>>()
                    .join(" ")
            };

            let row = FavoriteRow {
                post_id,
                preview_url: as_str(p.get("preview_url")),
                sample_url: as_str(p.get("sample_url")),
                file_url: as_str(p.get("file_url")),
                width: as_i64(p.get("width")),
                height: as_i64(p.get("height")),
                rating: as_str(p.get("rating")),
                source: as_str(p.get("source")),
                all_tags: tags_str.clone(),
                artist_tags: join_type(1),
                character_tags: join_type(4),
                copyright_tags: join_type(3),
                collection_name: "Imported from Gelbooru".into(),
                note: String::new(),
                posted_at: as_str(p.get("created_at")),
                favorited_at: None,
            };

            let fav_time = fav_dates
                .get(&post_id)
                .cloned()
                .unwrap_or_else(|| parse_fav_timestamp(None));

            if db.upsert_favorite(&row, Some(&fav_time), true)? {
                imported += 1;
            } else {
                skipped += 1;
            }
        }

        if count < 100 || min_id == i64::MAX || before_id.is_some_and(|b| min_id >= b) {
            break;
        }
        before_id = Some(min_id);
        sleep(Duration::from_millis(250)).await;
    }

    Ok((imported, skipped))
}
