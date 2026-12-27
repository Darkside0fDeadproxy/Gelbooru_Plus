use rusqlite::{params, params_from_iter, types::Value, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub api_key: String,
    pub user_id: String,
    pub poll_minutes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagMeta {
    #[serde(rename = "type")]
    pub tag_type: i32,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewItem {
    pub id: i64,
    pub preview_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FollowedArtistRow {
    pub tag_name: String,
    pub last_seen_post_id: i64,
    pub latest_post_id: i64,
    pub new_count: i64,
    pub previews_json: String,
    pub followed_at: Option<String>,
    pub last_checked_at: Option<String>,
    pub previews: Vec<PreviewItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FavoriteRow {
    pub post_id: i64,
    pub preview_url: String,
    pub sample_url: String,
    pub file_url: String,
    pub width: i64,
    pub height: i64,
    pub rating: String,
    pub source: String,
    pub all_tags: String,
    pub artist_tags: String,
    pub character_tags: String,
    pub copyright_tags: String,
    pub collection_name: String,
    pub note: String,
    pub posted_at: String,
    pub favorited_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FavFacets {
    pub artists: Vec<(String, usize)>,
    pub collections: Vec<(String, usize)>,
}

pub struct Db {
    conn: Mutex<Connection>,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS followed_artists (
                tag_name TEXT PRIMARY KEY,
                last_seen_post_id INTEGER DEFAULT 0,
                latest_post_id INTEGER DEFAULT 0,
                new_count INTEGER DEFAULT 0,
                previews_json TEXT DEFAULT '[]',
                followed_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                last_checked_at DATETIME
            );
            CREATE TABLE IF NOT EXISTS favorites (
                post_id INTEGER PRIMARY KEY,
                preview_url TEXT,
                sample_url TEXT,
                file_url TEXT,
                width INTEGER,
                height INTEGER,
                rating TEXT,
                source TEXT,
                all_tags TEXT,
                artist_tags TEXT DEFAULT '',
                character_tags TEXT DEFAULT '',
                copyright_tags TEXT DEFAULT '',
                collection_name TEXT DEFAULT 'Uncategorized',
                note TEXT DEFAULT '',
                posted_at TEXT DEFAULT '',
                favorited_at DATETIME DEFAULT CURRENT_TIMESTAMP
            );
            CREATE TABLE IF NOT EXISTS tag_cache (
                name TEXT PRIMARY KEY,
                type INTEGER NOT NULL,
                count INTEGER DEFAULT 0,
                updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
            );
            CREATE TABLE IF NOT EXISTS app_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn seed_env_if_empty(&self, api_key: &str, user_id: &str, poll_minutes: Option<u64>) {
        let Ok(conn) = self.conn.lock() else { return };
        let insert_if_missing = |k: &str, v: &str| {
            let exists: Option<String> = conn
                .query_row(
                    "SELECT value FROM app_settings WHERE key = ?1",
                    params![k],
                    |r| r.get(0),
                )
                .optional()
                .ok()
                .flatten();
            if exists.as_deref().unwrap_or("").is_empty() && !v.is_empty() {
                let _ = conn.execute(
                    "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![k, v],
                );
            }
        };
        insert_if_missing("api_key", api_key);
        insert_if_missing("user_id", user_id);
        if let Some(pm) = poll_minutes {
            insert_if_missing("poll_minutes", &pm.to_string());
        }
    }

    pub fn get_settings(&self) -> AppSettings {
        let Ok(conn) = self.conn.lock() else {
            return AppSettings {
                api_key: String::new(),
                user_id: String::new(),
                poll_minutes: 15,
            };
        };
        let get_val = |k: &str| -> String {
            conn.query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                params![k],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
            .unwrap_or_default()
        };
        let poll = get_val("poll_minutes").parse::<u64>().unwrap_or(15).clamp(1, 1440);
        AppSettings {
            api_key: get_val("api_key"),
            user_id: get_val("user_id"),
            poll_minutes: poll,
        }
    }

    pub fn save_settings(&self, api_key: &str, user_id: &str, poll_minutes: u64) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let upsert = |k: &str, v: &str| -> Result<(), String> {
            conn.execute(
                "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![k, v],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        };
        upsert("api_key", api_key.trim())?;
        upsert("user_id", user_id.trim())?;
        upsert("poll_minutes", &poll_minutes.clamp(1, 1440).to_string())?;
        Ok(())
    }

    pub fn get_cached_tags(&self, names: &[String]) -> HashMap<String, TagMeta> {
        let mut map = HashMap::new();
        let Ok(conn) = self.conn.lock() else { return map };
        let Ok(mut stmt) = conn.prepare("SELECT type, count FROM tag_cache WHERE name = ?1") else {
            return map;
        };
        for name in names {
            if let Ok(Some(meta)) = stmt
                .query_row(params![name], |r| {
                    Ok(TagMeta {
                        tag_type: r.get(0)?,
                        count: r.get(1)?,
                    })
                })
                .optional()
            {
                map.insert(name.clone(), meta);
            }
        }
        map
    }

    pub fn upsert_tag_cache(&self, items: &[(String, i32, i64)]) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO tag_cache (name, type, count, updated_at)
                     VALUES (?1, ?2, ?3, CURRENT_TIMESTAMP)
                     ON CONFLICT(name) DO UPDATE SET
                       type = excluded.type,
                       count = excluded.count,
                       updated_at = CURRENT_TIMESTAMP",
                )
                .map_err(|e| e.to_string())?;
            for (name, t_type, count) in items {
                stmt.execute(params![name, t_type, count])
                    .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn all_favorite_ids(&self) -> HashSet<i64> {
        let mut set = HashSet::new();
        let Ok(conn) = self.conn.lock() else { return set };
        let Ok(mut stmt) = conn.prepare("SELECT post_id FROM favorites") else {
            return set;
        };
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, i64>(0)) {
            for r in rows.flatten() {
                set.insert(r);
            }
        }
        set
    }

    pub fn all_followed_tags(&self) -> HashSet<String> {
        let mut set = HashSet::new();
        let Ok(conn) = self.conn.lock() else { return set };
        let Ok(mut stmt) = conn.prepare("SELECT tag_name FROM followed_artists") else {
            return set;
        };
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for r in rows.flatten() {
                set.insert(r);
            }
        }
        set
    }

    pub fn get_favorite(&self, post_id: i64) -> Option<FavoriteRow> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT post_id, preview_url, sample_url, file_url, width, height, rating, source,
                    all_tags, artist_tags, character_tags, copyright_tags, collection_name,
                    note, posted_at, favorited_at
             FROM favorites WHERE post_id = ?1",
            params![post_id],
            Self::map_favorite_row,
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn upsert_favorite(
        &self,
        row: &FavoriteRow,
        custom_fav_at: Option<&str>,
        ignore_if_exists: bool,
    ) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let changed = if ignore_if_exists {
            conn.execute(
                "INSERT INTO favorites (
                    post_id, preview_url, sample_url, file_url, width, height, rating, source,
                    all_tags, artist_tags, character_tags, copyright_tags, collection_name,
                    note, posted_at, favorited_at
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,COALESCE(?16, CURRENT_TIMESTAMP))
                 ON CONFLICT(post_id) DO NOTHING",
                params![
                    row.post_id,
                    row.preview_url,
                    row.sample_url,
                    row.file_url,
                    row.width,
                    row.height,
                    row.rating,
                    row.source,
                    row.all_tags,
                    row.artist_tags,
                    row.character_tags,
                    row.copyright_tags,
                    row.collection_name,
                    row.note,
                    row.posted_at,
                    custom_fav_at
                ],
            )
            .map_err(|e| e.to_string())?
        } else {
            conn.execute(
                "INSERT INTO favorites (
                    post_id, preview_url, sample_url, file_url, width, height, rating, source,
                    all_tags, artist_tags, character_tags, copyright_tags, collection_name, note, posted_at
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
                 ON CONFLICT(post_id) DO UPDATE SET
                   collection_name = excluded.collection_name,
                   note = excluded.note",
                params![
                    row.post_id,
                    row.preview_url,
                    row.sample_url,
                    row.file_url,
                    row.width,
                    row.height,
                    row.rating,
                    row.source,
                    row.all_tags,
                    row.artist_tags,
                    row.character_tags,
                    row.copyright_tags,
                    row.collection_name,
                    row.note,
                    row.posted_at
                ],
            )
            .map_err(|e| e.to_string())?
        };
        Ok(changed > 0)
    }

    pub fn delete_favorite(&self, post_id: i64) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM favorites WHERE post_id = ?1", params![post_id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_favorites(
        &self,
        q: &str,
        artist: &str,
        collection: &str,
        sort: &str,
    ) -> Result<(Vec<FavoriteRow>, FavFacets), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut sql = String::from(
            "SELECT post_id, preview_url, sample_url, file_url, width, height, rating, source,
                    all_tags, artist_tags, character_tags, copyright_tags, collection_name,
                    note, posted_at, favorited_at
             FROM favorites WHERE 1=1",
        );
        let mut bind: Vec<Value> = Vec::new();

        if !q.is_empty() {
            let pat = format!("%{}%", q.to_lowercase());
            sql.push_str(
                " AND (LOWER(all_tags) LIKE ? OR LOWER(artist_tags) LIKE ?
                       OR LOWER(character_tags) LIKE ? OR LOWER(note) LIKE ?)",
            );
            bind.extend([
                Value::Text(pat.clone()),
                Value::Text(pat.clone()),
                Value::Text(pat.clone()),
                Value::Text(pat),
            ]);
        }
        if !artist.is_empty() {
            sql.push_str(" AND (' ' || artist_tags || ' ') LIKE ?");
            bind.push(Value::Text(format!("% {artist} %")));
        }
        if !collection.is_empty() {
            sql.push_str(" AND collection_name = ?");
            bind.push(Value::Text(collection.to_string()));
        }

        let order_sql = match sort {
            "favorited_asc" => "favorited_at ASC",
            "posted_desc" => "post_id DESC",
            "posted_asc" => "post_id ASC",
            "artist_asc" => "artist_tags ASC, post_id DESC",
            _ => "favorited_at DESC",
        };
        sql.push_str(" ORDER BY ");
        sql.push_str(order_sql);

        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params_from_iter(bind), Self::map_favorite_row)
            .map_err(|e| e.to_string())?;
        let items: Vec<FavoriteRow> = rows.flatten().collect();

        let mut artist_counts: HashMap<String, usize> = HashMap::new();
        let mut col_counts: HashMap<String, usize> = HashMap::new();
        let mut f_stmt = conn
            .prepare("SELECT artist_tags, collection_name FROM favorites")
            .map_err(|e| e.to_string())?;
        let f_rows = f_stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                ))
            })
            .map_err(|e| e.to_string())?;
        for (a_tags, col) in f_rows.flatten() {
            let col_name = if col.trim().is_empty() {
                "Uncategorized".to_string()
            } else {
                col
            };
            *col_counts.entry(col_name).or_insert(0) += 1;
            for a in a_tags.split_whitespace() {
                *artist_counts.entry(a.to_string()).or_insert(0) += 1;
            }
        }

        let mut artists: Vec<(String, usize)> = artist_counts.into_iter().collect();
        artists.sort_by(|a, b| b.1.cmp(&a.1));
        let mut collections: Vec<(String, usize)> = col_counts.into_iter().collect();
        collections.sort_by(|a, b| b.1.cmp(&a.1));

        Ok((items, FavFacets { artists, collections }))
    }

    pub fn list_followed_artists(&self) -> Result<(Vec<FollowedArtistRow>, i64), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT tag_name, last_seen_post_id, latest_post_id, new_count,
                        previews_json, followed_at, last_checked_at
                 FROM followed_artists
                 ORDER BY new_count DESC, latest_post_id DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                let p_json: String = r.get::<_, Option<String>>(4)?.unwrap_or_else(|| "[]".into());
                let previews: Vec<PreviewItem> = serde_json::from_str(&p_json).unwrap_or_default();
                Ok(FollowedArtistRow {
                    tag_name: r.get(0)?,
                    last_seen_post_id: r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                    latest_post_id: r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                    new_count: r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    previews_json: p_json,
                    followed_at: r.get(5)?,
                    last_checked_at: r.get(6)?,
                    previews,
                })
            })
            .map_err(|e| e.to_string())?;
        let list: Vec<FollowedArtistRow> = rows.flatten().collect();
        let total_new = list.iter().map(|i| i.new_count).sum();
        Ok((list, total_new))
    }

    pub fn list_followed_tag_names(&self) -> Vec<String> {
        self.all_followed_tags().into_iter().collect()
    }

    pub fn upsert_followed_sync(
        &self,
        tag_name: &str,
        latest_id: i64,
        post_ids: &[i64],
        previews_json: &str,
        initial_follow: bool,
    ) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let existing: Option<(i64, i64)> = conn
            .query_row(
                "SELECT last_seen_post_id, latest_post_id FROM followed_artists WHERE tag_name = ?1",
                params![tag_name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        if existing.is_none() || initial_follow {
            conn.execute(
                "INSERT INTO followed_artists (
                    tag_name, last_seen_post_id, latest_post_id, new_count, previews_json, last_checked_at
                 ) VALUES (?1, ?2, ?3, 0, ?4, CURRENT_TIMESTAMP)
                 ON CONFLICT(tag_name) DO UPDATE SET
                   latest_post_id = excluded.latest_post_id,
                   previews_json = excluded.previews_json,
                   last_checked_at = CURRENT_TIMESTAMP",
                params![tag_name, latest_id, latest_id, previews_json],
            )
            .map_err(|e| e.to_string())?;
            Ok(0)
        } else {
            let (last_seen, prev_latest) = existing.unwrap();
            let unread = post_ids.iter().filter(|&&id| id > last_seen).count() as i64;
            let newly_uploaded = post_ids.iter().filter(|&&id| id > prev_latest).count() as i64;
            let max_latest = latest_id.max(prev_latest);
            conn.execute(
                "UPDATE followed_artists
                 SET latest_post_id = ?1, new_count = ?2, previews_json = ?3, last_checked_at = CURRENT_TIMESTAMP
                 WHERE tag_name = ?4",
                params![max_latest, unread, previews_json, tag_name],
            )
            .map_err(|e| e.to_string())?;
            Ok(newly_uploaded)
        }
    }

    pub fn unfollow_artist(&self, tag_name: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM followed_artists WHERE tag_name = ?1", params![tag_name])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn mark_artist_seen(&self, tag_name: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE followed_artists SET last_seen_post_id = latest_post_id, new_count = 0 WHERE tag_name = ?1",
            params![tag_name],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn map_favorite_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<FavoriteRow> {
        Ok(FavoriteRow {
            post_id: r.get(0)?,
            preview_url: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            sample_url: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            file_url: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            width: r.get::<_, Option<i64>>(4)?.unwrap_or(0),
            height: r.get::<_, Option<i64>>(5)?.unwrap_or(0),
            rating: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
            source: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
            all_tags: r.get::<_, Option<String>>(8)?.unwrap_or_default(),
            artist_tags: r.get::<_, Option<String>>(9)?.unwrap_or_default(),
            character_tags: r.get::<_, Option<String>>(10)?.unwrap_or_default(),
            copyright_tags: r.get::<_, Option<String>>(11)?.unwrap_or_default(),
            collection_name: r
                .get::<_, Option<String>>(12)?
                .unwrap_or_else(|| "Uncategorized".into()),
            note: r.get::<_, Option<String>>(13)?.unwrap_or_default(),
            posted_at: r.get::<_, Option<String>>(14)?.unwrap_or_default(),
            favorited_at: r.get(15)?,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagCacheRow {
    pub name: String,
    #[serde(rename = "type")]
    pub tag_type: i32,
    #[serde(default)]
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupBundle {
    #[serde(default = "default_backup_ver")]
    pub version: u32,
    #[serde(default)]
    pub followed_artists: Vec<FollowedArtistRow>,
    #[serde(default)]
    pub favorites: Vec<FavoriteRow>,
    #[serde(default)]
    pub tag_cache: Vec<TagCacheRow>,
}

fn default_backup_ver() -> u32 {
    1
}

impl Db {
    pub fn export_backup(&self) -> Result<BackupBundle, String> {
        let (followed_artists, _) = self.list_followed_artists()?;
        let (favorites, _) = self.list_favorites("", "", "", "favorited_desc")?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT name, type, count FROM tag_cache")
            .map_err(|e| e.to_string())?;
        let tag_cache: Vec<TagCacheRow> = stmt
            .query_map([], |r| {
                Ok(TagCacheRow {
                    name: r.get(0)?,
                    tag_type: r.get(1)?,
                    count: r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                })
            })
            .map_err(|e| e.to_string())?
            .flatten()
            .collect();
        Ok(BackupBundle {
            version: 1,
            followed_artists,
            favorites,
            tag_cache,
        })
    }

    pub fn read_sqlite_as_bundle(path: &Path) -> Result<BackupBundle, String> {
        let ext_db = Self::open(path)?;
        ext_db.export_backup()
    }

    pub fn merge_backup(&self, bundle: BackupBundle) -> Result<(usize, usize), String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let mut new_artists = 0usize;
        let mut new_favs = 0usize;

        for a in bundle.followed_artists {
            let existing: Option<(i64, i64, i64)> = tx
                .query_row(
                    "SELECT last_seen_post_id, latest_post_id, new_count
                     FROM followed_artists WHERE tag_name = ?1",
                    params![a.tag_name],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;

            let p_json = if a.previews_json.trim().is_empty() {
                serde_json::to_string(&a.previews).unwrap_or_else(|_| "[]".into())
            } else {
                a.previews_json
            };

            if let Some((old_seen, old_latest, old_new)) = existing {
                let merged_seen = old_seen.max(a.last_seen_post_id);
                let merged_latest = old_latest.max(a.latest_post_id);
                let merged_new = if merged_seen >= merged_latest {
                    0
                } else {
                    old_new.max(a.new_count)
                };
                if a.latest_post_id > old_latest {
                    tx.execute(
                        "UPDATE followed_artists
                         SET last_seen_post_id = ?1, latest_post_id = ?2, new_count = ?3,
                             previews_json = ?4, last_checked_at = COALESCE(?5, last_checked_at)
                         WHERE tag_name = ?6",
                        params![merged_seen, merged_latest, merged_new, p_json, a.last_checked_at, a.tag_name],
                    )
                    .map_err(|e| e.to_string())?;
                } else {
                    tx.execute(
                        "UPDATE followed_artists
                         SET last_seen_post_id = ?1, new_count = ?2
                         WHERE tag_name = ?3",
                        params![merged_seen, merged_new, a.tag_name],
                    )
                    .map_err(|e| e.to_string())?;
                }
            } else {
                tx.execute(
                    "INSERT INTO followed_artists (
                        tag_name, last_seen_post_id, latest_post_id, new_count,
                        previews_json, followed_at, last_checked_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, COALESCE(?6, CURRENT_TIMESTAMP), ?7)",
                    params![
                        a.tag_name, a.last_seen_post_id, a.latest_post_id,
                        a.new_count, p_json, a.followed_at, a.last_checked_at
                    ],
                )
                .map_err(|e| e.to_string())?;
                new_artists += 1;
            }
        }

        for f in bundle.favorites {
            let exists: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM favorites WHERE post_id = ?1",
                    params![f.post_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if exists.is_none() {
                new_favs += 1;
            }
            tx.execute(
                "INSERT INTO favorites (
                    post_id, preview_url, sample_url, file_url, width, height, rating, source,
                    all_tags, artist_tags, character_tags, copyright_tags, collection_name,
                    note, posted_at, favorited_at
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,COALESCE(?16, CURRENT_TIMESTAMP))
                 ON CONFLICT(post_id) DO UPDATE SET
                    collection_name = CASE
                        WHEN favorites.collection_name IN ('', 'Uncategorized', 'Imported from Gelbooru')
                             AND excluded.collection_name NOT IN ('', 'Uncategorized', 'Imported from Gelbooru')
                        THEN excluded.collection_name
                        ELSE favorites.collection_name
                    END,
                    note = CASE
                        WHEN TRIM(COALESCE(favorites.note, '')) = '' AND TRIM(COALESCE(excluded.note, '')) != ''
                        THEN excluded.note
                        ELSE favorites.note
                    END,
                    artist_tags = CASE WHEN TRIM(COALESCE(favorites.artist_tags, '')) = '' THEN excluded.artist_tags ELSE favorites.artist_tags END,
                    character_tags = CASE WHEN TRIM(COALESCE(favorites.character_tags, '')) = '' THEN excluded.character_tags ELSE favorites.character_tags END,
                    copyright_tags = CASE WHEN TRIM(COALESCE(favorites.copyright_tags, '')) = '' THEN excluded.copyright_tags ELSE favorites.copyright_tags END",
                params![
                    f.post_id, f.preview_url, f.sample_url, f.file_url,
                    f.width, f.height, f.rating, f.source, f.all_tags,
                    f.artist_tags, f.character_tags, f.copyright_tags,
                    f.collection_name, f.note, f.posted_at, f.favorited_at
                ],
            )
            .map_err(|e| e.to_string())?;
        }

        for t in bundle.tag_cache {
            tx.execute(
                "INSERT INTO tag_cache (name, type, count, updated_at)
                 VALUES (?1, ?2, ?3, CURRENT_TIMESTAMP)
                 ON CONFLICT(name) DO UPDATE SET
                   type = excluded.type,
                   count = MAX(tag_cache.count, excluded.count)",
                params![t.name, t.tag_type, t.count],
            )
            .map_err(|e| e.to_string())?;
        }

        tx.commit().map_err(|e| e.to_string())?;
        Ok((new_artists, new_favs))
    }
}
