use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use directories::ProjectDirs;
use rusqlite::{Connection, OptionalExtension, params};

use crate::alerts::{match_keywords, normalize_for_match};
use crate::model::{
    AlertKeyword, AppSettings, Channel, ChannelStats, FeedSummary, RawMessage, RepostEntry,
    UnifiedDeal, channel_color_index,
};
use crate::url_canon::ResolvedUrl;

#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
    db_path: Option<PathBuf>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store")
            .field("db_path", &self.db_path)
            .finish()
    }
}

impl Store {
    pub fn default_db_path() -> Result<PathBuf> {
        let dirs = ProjectDirs::from("com", "promogram", "promogram")
            .context("could not resolve application data directory")?;
        let data_dir = dirs.data_dir();
        std::fs::create_dir_all(data_dir)
            .with_context(|| format!("failed to create data directory {}", data_dir.display()))?;
        Ok(data_dir.join("promogram.db"))
    }

    pub fn open_default() -> Result<Self> {
        let path = Self::default_db_path()?;
        Self::open(&path)
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&path)
            .with_context(|| format!("failed to open SQLite DB at {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path: Some(path),
        };
        store.init_schema()?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path: None,
        };
        store.init_schema()?;
        Ok(store)
    }

    pub fn db_path(&self) -> Option<&Path> {
        self.db_path.as_deref()
    }

    fn init_schema(&self) -> Result<()> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS channels (
                handle TEXT PRIMARY KEY,
                url TEXT NOT NULL,
                title TEXT NOT NULL,
                avatar_url TEXT,
                enabled INTEGER NOT NULL DEFAULT 1,
                color_index INTEGER NOT NULL DEFAULT 0,
                last_synced_at TEXT,
                last_error TEXT,
                added_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS raw_messages (
                channel_handle TEXT NOT NULL,
                message_id INTEGER NOT NULL,
                posted_at TEXT NOT NULL,
                permalink TEXT NOT NULL,
                text TEXT NOT NULL,
                coupons_json TEXT NOT NULL,
                price_label TEXT,
                photo_url TEXT,
                raw_url TEXT,
                resolved_url TEXT,
                canonical_url TEXT,
                canonical_key TEXT NOT NULL,
                store_name TEXT,
                views TEXT,
                fetched_at TEXT NOT NULL,
                PRIMARY KEY (channel_handle, message_id)
            );

            CREATE INDEX IF NOT EXISTS idx_raw_messages_canonical_key
                ON raw_messages(canonical_key);
            CREATE INDEX IF NOT EXISTS idx_raw_messages_posted_at
                ON raw_messages(posted_at DESC);

            CREATE TABLE IF NOT EXISTS resolved_urls (
                raw_url TEXT PRIMARY KEY,
                resolved_url TEXT NOT NULL,
                canonical_url TEXT NOT NULL,
                canonical_key TEXT NOT NULL,
                store_name TEXT,
                resolved_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS favorites (
                canonical_key TEXT PRIMARY KEY,
                favorited_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS alert_keywords (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                keyword TEXT NOT NULL UNIQUE,
                normalized TEXT NOT NULL UNIQUE,
                enabled INTEGER NOT NULL DEFAULT 1,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS app_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )?;
        Ok(())
    }

    pub fn add_channel(&self, handle: &str, title: Option<&str>) -> Result<Channel> {
        let clean = handle.trim_start_matches('@').to_ascii_lowercase();
        let url = format!("https://t.me/{clean}");
        let display_title = title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&clean)
            .to_string();
        let color_idx = channel_color_index(&clean);
        let now = Utc::now();
        let now_str = now.to_rfc3339();

        let conn = self.conn.lock().expect("store mutex poisoned");
        conn.execute(
            "
            INSERT INTO channels (handle, url, title, avatar_url, enabled, color_index, last_synced_at, last_error, added_at)
            VALUES (?1, ?2, ?3, NULL, 1, ?4, NULL, NULL, ?5)
            ON CONFLICT(handle) DO UPDATE SET
                enabled = 1,
                url = excluded.url
            ",
            params![clean, url, display_title, color_idx as i64, now_str],
        )?;

        drop(conn);
        self.get_channel(&clean)?
            .context("inserted channel could not be read back")
    }

    pub fn get_channel(&self, handle: &str) -> Result<Option<Channel>> {
        let clean = handle.trim_start_matches('@').to_ascii_lowercase();
        let conn = self.conn.lock().expect("store mutex poisoned");
        let row = conn
            .query_row(
                "SELECT handle, url, title, avatar_url, enabled, color_index, last_synced_at, last_error, added_at
                 FROM channels WHERE handle = ?1",
                params![clean],
                row_to_channel,
            )
            .optional()?;
        Ok(row)
    }

    pub fn remove_channel(&self, handle: &str) -> Result<()> {
        let clean = handle.trim_start_matches('@').to_ascii_lowercase();
        let conn = self.conn.lock().expect("store mutex poisoned");
        conn.execute(
            "DELETE FROM raw_messages WHERE channel_handle = ?1",
            params![clean],
        )?;
        conn.execute("DELETE FROM channels WHERE handle = ?1", params![clean])?;
        Ok(())
    }

    pub fn set_channel_enabled(&self, handle: &str, enabled: bool) -> Result<()> {
        let clean = handle.trim_start_matches('@').to_ascii_lowercase();
        let conn = self.conn.lock().expect("store mutex poisoned");
        conn.execute(
            "UPDATE channels SET enabled = ?2 WHERE handle = ?1",
            params![clean, i64::from(enabled)],
        )?;
        Ok(())
    }

    pub fn update_channel_sync_status(
        &self,
        handle: &str,
        title: Option<&str>,
        avatar_url: Option<&str>,
        last_error: Option<&str>,
    ) -> Result<()> {
        let clean = handle.trim_start_matches('@').to_ascii_lowercase();
        let now_str = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("store mutex poisoned");
        conn.execute(
            "
            UPDATE channels
            SET
                title = COALESCE(NULLIF(?2, ''), title),
                avatar_url = COALESCE(?3, avatar_url),
                last_synced_at = ?4,
                last_error = ?5
            WHERE handle = ?1
            ",
            params![clean, title.unwrap_or(""), avatar_url, now_str, last_error],
        )?;
        Ok(())
    }

    pub fn list_channels(&self) -> Result<Vec<Channel>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT handle, url, title, avatar_url, enabled, color_index, last_synced_at, last_error, added_at
             FROM channels
             ORDER BY added_at ASC, handle ASC",
        )?;
        let rows = stmt.query_map([], row_to_channel)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn channel_message_count(&self, handle: &str) -> Result<usize> {
        let clean = handle.trim_start_matches('@').to_ascii_lowercase();
        let conn = self.conn.lock().expect("store mutex poisoned");
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM raw_messages WHERE channel_handle = ?1",
            params![clean],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    pub fn channel_message_counts(&self) -> Result<HashMap<String, usize>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT channel_handle, COUNT(*) FROM raw_messages GROUP BY channel_handle",
        )?;
        let rows = stmt.query_map([], |r| {
            let h: String = r.get(0)?;
            let c: i64 = r.get(1)?;
            Ok((h, c.max(0) as usize))
        })?;
        let mut map = HashMap::new();
        for r in rows {
            let (h, c) = r?;
            map.insert(h, c);
        }
        Ok(map)
    }

    pub fn list_known_canonical_keys(&self) -> Result<HashSet<String>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare("SELECT DISTINCT canonical_key FROM raw_messages")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut keys = HashSet::new();
        for r in rows {
            keys.insert(r?);
        }
        Ok(keys)
    }

    pub fn get_resolved_url(&self, raw_url: &str) -> Result<Option<ResolvedUrl>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let row = conn
            .query_row(
                "SELECT raw_url, resolved_url, canonical_url, canonical_key, store_name
                 FROM resolved_urls WHERE raw_url = ?1",
                params![raw_url],
                |r| {
                    Ok(ResolvedUrl {
                        raw_url: r.get(0)?,
                        resolved_url: r.get(1)?,
                        canonical_url: r.get(2)?,
                        canonical_key: r.get(3)?,
                        store_name: r.get(4)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn upsert_resolved_url(&self, resolved: &ResolvedUrl) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("store mutex poisoned");
        conn.execute(
            "
            INSERT INTO resolved_urls (raw_url, resolved_url, canonical_url, canonical_key, store_name, resolved_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT(raw_url) DO UPDATE SET
                resolved_url = excluded.resolved_url,
                canonical_url = excluded.canonical_url,
                canonical_key = excluded.canonical_key,
                store_name = excluded.store_name,
                resolved_at = excluded.resolved_at
            ",
            params![
                resolved.raw_url,
                resolved.resolved_url,
                resolved.canonical_url,
                resolved.canonical_key,
                resolved.store_name,
                now
            ],
        )?;
        Ok(())
    }

    pub fn upsert_raw_messages(&self, messages: &[RawMessage]) -> Result<usize> {
        if messages.is_empty() {
            return Ok(0);
        }
        let now_str = Utc::now().to_rfc3339();
        let mut conn = self.conn.lock().expect("store mutex poisoned");
        let tx = conn.transaction()?;

        let mut inserted = 0usize;
        {
            let mut exists_stmt = tx.prepare(
                "SELECT 1 FROM raw_messages WHERE channel_handle = ?1 AND message_id = ?2",
            )?;
            let mut upsert_stmt = tx.prepare(
                "
                INSERT INTO raw_messages (
                    channel_handle, message_id, posted_at, permalink, text,
                    coupons_json, price_label, photo_url, raw_url, resolved_url,
                    canonical_url, canonical_key, store_name, views, fetched_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                ON CONFLICT(channel_handle, message_id) DO UPDATE SET
                    posted_at = excluded.posted_at,
                    permalink = excluded.permalink,
                    text = excluded.text,
                    coupons_json = excluded.coupons_json,
                    price_label = excluded.price_label,
                    photo_url = excluded.photo_url,
                    raw_url = excluded.raw_url,
                    resolved_url = excluded.resolved_url,
                    canonical_url = excluded.canonical_url,
                    canonical_key = excluded.canonical_key,
                    store_name = excluded.store_name,
                    views = excluded.views,
                    fetched_at = excluded.fetched_at
                ",
            )?;

            for msg in messages {
                let handle = msg.channel_handle.trim_start_matches('@').to_ascii_lowercase();
                let existed: Option<i64> = exists_stmt
                    .query_row(params![handle, msg.message_id], |r| r.get(0))
                    .optional()?;
                if existed.is_none() {
                    inserted += 1;
                }
                let coupons_json = serde_json::to_string(&msg.coupons)?;
                upsert_stmt.execute(params![
                    handle,
                    msg.message_id,
                    msg.posted_at.to_rfc3339(),
                    msg.permalink,
                    msg.text,
                    coupons_json,
                    msg.price_label,
                    msg.photo_url,
                    msg.raw_url,
                    msg.resolved_url,
                    msg.canonical_url,
                    msg.canonical_key,
                    msg.store_name,
                    msg.views,
                    now_str
                ])?;
            }
        }

        tx.commit()?;
        Ok(inserted)
    }

    pub fn toggle_favorite(&self, canonical_key: &str) -> Result<bool> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let existing: Option<String> = conn
            .query_row(
                "SELECT favorited_at FROM favorites WHERE canonical_key = ?1",
                params![canonical_key],
                |r| r.get(0),
            )
            .optional()?;

        if existing.is_some() {
            conn.execute(
                "DELETE FROM favorites WHERE canonical_key = ?1",
                params![canonical_key],
            )?;
            Ok(false)
        } else {
            let now = Utc::now().to_rfc3339();
            conn.execute(
                "INSERT INTO favorites (canonical_key, favorited_at) VALUES (?1, ?2)",
                params![canonical_key, now],
            )?;
            Ok(true)
        }
    }

    pub fn list_favorite_keys(&self) -> Result<HashMap<String, DateTime<Utc>>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare("SELECT canonical_key, favorited_at FROM favorites")?;
        let rows = stmt.query_map([], |r| {
            let key: String = r.get(0)?;
            let ts: String = r.get(1)?;
            Ok((key, ts))
        })?;
        let mut map = HashMap::new();
        for r in rows {
            let (key, ts) = r?;
            if let Ok(dt) = DateTime::parse_from_rfc3339(&ts) {
                map.insert(key, dt.with_timezone(&Utc));
            }
        }
        Ok(map)
    }

    pub fn add_alert_keyword(&self, keyword: &str) -> Result<AlertKeyword> {
        let trimmed = keyword.trim();
        let norm = normalize_for_match(trimmed);
        anyhow::ensure!(!norm.is_empty(), "Alert keyword cannot be empty.");

        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("store mutex poisoned");
        conn.execute(
            "
            INSERT INTO alert_keywords (keyword, normalized, enabled, created_at)
            VALUES (?1, ?2, 1, ?3)
            ON CONFLICT(normalized) DO UPDATE SET
                keyword = excluded.keyword,
                enabled = 1
            ",
            params![trimmed, norm, now],
        )?;

        let row = conn.query_row(
            "SELECT id, keyword, normalized, enabled, created_at FROM alert_keywords WHERE normalized = ?1",
            params![norm],
            |r| {
                let ts: String = r.get(4)?;
                let created_at = DateTime::parse_from_rfc3339(&ts)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                Ok(AlertKeyword {
                    id: r.get(0)?,
                    keyword: r.get(1)?,
                    normalized: r.get(2)?,
                    enabled: r.get::<_, i64>(3)? != 0,
                    match_count: 0,
                    created_at,
                })
            },
        )?;
        Ok(row)
    }

    pub fn remove_alert_keyword(&self, id: i64) -> Result<()> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        conn.execute("DELETE FROM alert_keywords WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn set_alert_keyword_enabled(&self, id: i64, enabled: bool) -> Result<()> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        conn.execute(
            "UPDATE alert_keywords SET enabled = ?2 WHERE id = ?1",
            params![id, i64::from(enabled)],
        )?;
        Ok(())
    }

    pub fn list_alert_keywords_raw(&self) -> Result<Vec<AlertKeyword>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, keyword, normalized, enabled, created_at
             FROM alert_keywords
             ORDER BY created_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let ts: String = r.get(4)?;
            let created_at = DateTime::parse_from_rfc3339(&ts)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            Ok(AlertKeyword {
                id: r.get(0)?,
                keyword: r.get(1)?,
                normalized: r.get(2)?,
                enabled: r.get::<_, i64>(3)? != 0,
                match_count: 0,
                created_at,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_alert_keywords(&self) -> Result<Vec<AlertKeyword>> {
        let mut keywords = self.list_alert_keywords_raw()?;
        if keywords.is_empty() {
            return Ok(keywords);
        }
        let feed = self.load_unified_deals()?;
        for kw in &mut keywords {
            let mut count = 0usize;
            for deal in feed.deals.iter().filter(|d| d.origin_enabled) {
                let hits = match_keywords(
                    &deal.origin.text,
                    deal.origin.canonical_url.as_deref(),
                    deal.origin.store_name.as_deref(),
                    std::slice::from_ref(&AlertKeyword {
                        enabled: true,
                        ..kw.clone()
                    }),
                );
                if !hits.is_empty() {
                    count += 1;
                }
            }
            kw.match_count = count;
        }
        Ok(keywords)
    }

    pub fn load_settings(&self) -> Result<AppSettings> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare("SELECT key, value FROM app_settings")?;
        let rows = stmt.query_map([], |r| {
            let k: String = r.get(0)?;
            let v: String = r.get(1)?;
            Ok((k, v))
        })?;

        let mut settings = AppSettings::default();
        for r in rows {
            let (k, v) = r?;
            match k.as_str() {
                "poll_interval_secs" => {
                    if let Ok(parsed) = v.parse::<u64>() {
                        settings.poll_interval_secs = parsed;
                    }
                }
                "resolve_redirects" => {
                    settings.resolve_redirects = v == "true" || v == "1";
                }
                "dark_mode" => {
                    settings.dark_mode = v == "true" || v == "1";
                }
                _ => {}
            }
        }
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let pairs = [
            ("poll_interval_secs", settings.poll_interval_secs.to_string()),
            ("resolve_redirects", settings.resolve_redirects.to_string()),
            ("dark_mode", settings.dark_mode.to_string()),
        ];
        for (k, v) in pairs {
            conn.execute(
                "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![k, v],
            )?;
        }
        Ok(())
    }

    pub fn clear_messages(&self) -> Result<()> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        conn.execute("DELETE FROM raw_messages", [])?;
        conn.execute("UPDATE channels SET last_synced_at = NULL, last_error = NULL", [])?;
        Ok(())
    }

    /// Deduplicate raw messages across channels, crediting the earliest poster as origin.
    pub fn load_unified_deals(&self) -> Result<FeedSummary> {
        let channels = self.list_channels()?;
        let channel_map: HashMap<String, Channel> = channels
            .into_iter()
            .map(|c| (c.handle.clone(), c))
            .collect();
        let favorites = self.list_favorite_keys()?;
        let keywords = self.list_alert_keywords_raw()?;

        let raw_rows: Vec<(RawMessage, bool)> = {
            let conn = self.conn.lock().expect("store mutex poisoned");
            let mut stmt = conn.prepare(
                "
                SELECT
                    m.channel_handle, m.message_id, m.posted_at, m.permalink, m.text,
                    m.coupons_json, m.price_label, m.photo_url, m.raw_url, m.resolved_url,
                    m.canonical_url, m.canonical_key, m.store_name, m.views,
                    COALESCE(c.enabled, 1) AS ch_enabled
                FROM raw_messages m
                LEFT JOIN channels c ON c.handle = m.channel_handle
                WHERE COALESCE(c.enabled, 1) = 1
                   OR m.canonical_key IN (SELECT canonical_key FROM favorites)
                ",
            )?;
            let rows = stmt.query_map([], |r| {
                let posted_str: String = r.get(2)?;
                let posted_at = DateTime::parse_from_rfc3339(&posted_str)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                let coupons_json: String = r.get(5)?;
                let coupons: Vec<String> = serde_json::from_str(&coupons_json).unwrap_or_default();
                let ch_enabled = r.get::<_, i64>(14)? != 0;

                Ok((
                    RawMessage {
                        channel_handle: r.get(0)?,
                        message_id: r.get(1)?,
                        posted_at,
                        permalink: r.get(3)?,
                        text: r.get(4)?,
                        coupons,
                        price_label: r.get(6)?,
                        photo_url: r.get(7)?,
                        raw_url: r.get(8)?,
                        resolved_url: r.get(9)?,
                        canonical_url: r.get(10)?,
                        canonical_key: r.get(11)?,
                        store_name: r.get(12)?,
                        views: r.get(13)?,
                    },
                    ch_enabled,
                ))
            })?;
            let mut vec = Vec::new();
            for row in rows {
                vec.push(row?);
            }
            vec
        };

        let mut total_enabled_messages = 0usize;
        let mut grouped: HashMap<String, Vec<(RawMessage, bool)>> = HashMap::new();
        for (msg, ch_enabled) in raw_rows {
            if ch_enabled {
                total_enabled_messages += 1;
            }
            grouped
                .entry(msg.canonical_key.clone())
                .or_default()
                .push((msg, ch_enabled));
        }

        let mut deals = Vec::with_capacity(grouped.len());
        let mut enabled_deal_count = 0usize;
        for (canonical_key, group) in grouped {
            let has_enabled = group.iter().any(|(_, enabled)| *enabled);
            let mut active_msgs: Vec<RawMessage> = if has_enabled {
                enabled_deal_count += 1;
                group
                    .into_iter()
                    .filter(|(_, enabled)| *enabled)
                    .map(|(m, _)| m)
                    .collect()
            } else {
                group.into_iter().map(|(m, _)| m).collect()
            };

            active_msgs.sort_by(|a, b| {
                a.posted_at
                    .cmp(&b.posted_at)
                    .then_with(|| a.channel_handle.cmp(&b.channel_handle))
                    .then_with(|| a.message_id.cmp(&b.message_id))
            });

            let origin = active_msgs.remove(0);
            let origin_channel = channel_map.get(&origin.channel_handle);
            let origin_channel_title = origin_channel
                .map(|c| c.title.clone())
                .unwrap_or_else(|| origin.channel_handle.clone());
            let origin_color_index = origin_channel
                .map(|c| c.color_index)
                .unwrap_or_else(|| channel_color_index(&origin.channel_handle));

            let mut seen_reposters = HashSet::new();
            seen_reposters.insert(origin.channel_handle.clone());
            let mut reposts = Vec::new();

            for msg in active_msgs {
                if seen_reposters.insert(msg.channel_handle.clone()) {
                    let ch = channel_map.get(&msg.channel_handle);
                    let delay_secs = (msg.posted_at - origin.posted_at).num_seconds().max(0);
                    reposts.push(RepostEntry {
                        channel_handle: msg.channel_handle.clone(),
                        channel_title: ch
                            .map(|c| c.title.clone())
                            .unwrap_or_else(|| msg.channel_handle.clone()),
                        color_index: ch
                            .map(|c| c.color_index)
                            .unwrap_or_else(|| channel_color_index(&msg.channel_handle)),
                        posted_at: msg.posted_at,
                        delay_secs,
                        permalink: msg.permalink,
                    });
                }
            }

            let favorited_at = favorites.get(&canonical_key).copied();
            let is_favorite = favorited_at.is_some();
            let matched_alerts = match_keywords(
                &origin.text,
                origin.canonical_url.as_deref(),
                origin.store_name.as_deref(),
                &keywords,
            );

            deals.push(UnifiedDeal {
                canonical_key,
                origin,
                origin_channel_title,
                origin_color_index,
                origin_enabled: has_enabled,
                reposts,
                is_favorite,
                favorited_at,
                matched_alerts,
            });
        }

        deals.sort_by(|a, b| {
            b.origin
                .posted_at
                .cmp(&a.origin.posted_at)
                .then_with(|| b.origin.message_id.cmp(&a.origin.message_id))
        });

        let duplicates_removed = total_enabled_messages.saturating_sub(enabled_deal_count);
        Ok(FeedSummary {
            deals,
            total_raw_messages: total_enabled_messages,
            duplicates_removed,
        })
    }

    /// Compute per-group originality metrics ("who breaks new deals vs only reposts").
    pub fn compute_channel_stats(&self) -> Result<Vec<ChannelStats>> {
        let channels = self.list_channels()?;
        let feed = self.load_unified_deals()?;

        let mut original_counts: HashMap<String, usize> = HashMap::new();
        let mut first_to_find_counts: HashMap<String, usize> = HashMap::new();
        let mut repost_counts: HashMap<String, usize> = HashMap::new();
        let mut delay_sums: HashMap<String, (i64, usize)> = HashMap::new();

        for deal in feed.deals.iter().filter(|d| d.origin_enabled) {
            *original_counts
                .entry(deal.origin.channel_handle.clone())
                .or_insert(0) += 1;
            if !deal.reposts.is_empty() {
                *first_to_find_counts
                    .entry(deal.origin.channel_handle.clone())
                    .or_insert(0) += 1;
            }
            for rep in &deal.reposts {
                *repost_counts.entry(rep.channel_handle.clone()).or_insert(0) += 1;
                let entry = delay_sums.entry(rep.channel_handle.clone()).or_insert((0, 0));
                entry.0 += rep.delay_secs;
                entry.1 += 1;
            }
        }

        let mut stats: Vec<ChannelStats> = channels
            .into_iter()
            .map(|ch| {
                let original_deals = if ch.enabled {
                    original_counts.get(&ch.handle).copied().unwrap_or(0)
                } else {
                    0
                };
                let first_to_find = if ch.enabled {
                    first_to_find_counts.get(&ch.handle).copied().unwrap_or(0)
                } else {
                    0
                };
                let reposts = if ch.enabled {
                    repost_counts.get(&ch.handle).copied().unwrap_or(0)
                } else {
                    0
                };
                let total_messages = original_deals + reposts;
                let originality_pct = if total_messages == 0 {
                    0.0
                } else {
                    (original_deals as f64 / total_messages as f64) * 100.0
                };
                let avg_repost_delay_secs = if ch.enabled {
                    delay_sums
                        .get(&ch.handle)
                        .and_then(|(sum, count)| (*count > 0).then_some(*sum as f64 / *count as f64))
                } else {
                    None
                };

                ChannelStats {
                    channel_handle: ch.handle,
                    channel_title: ch.title,
                    color_index: ch.color_index,
                    enabled: ch.enabled,
                    original_deals,
                    first_to_find,
                    reposts,
                    total_messages,
                    originality_pct,
                    avg_repost_delay_secs,
                }
            })
            .collect();

        stats.sort_by(|a, b| {
            b.originality_pct
                .partial_cmp(&a.originality_pct)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.original_deals.cmp(&a.original_deals))
                .then_with(|| a.channel_title.cmp(&b.channel_title))
        });

        Ok(stats)
    }
}

fn parse_opt_dt(raw: Option<String>) -> Option<DateTime<Utc>> {
    raw.and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
        .map(|d| d.with_timezone(&Utc))
}

fn row_to_channel(r: &rusqlite::Row<'_>) -> rusqlite::Result<Channel> {
    let added_str: String = r.get(8)?;
    let added_at = DateTime::parse_from_rfc3339(&added_str)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());

    Ok(Channel {
        handle: r.get(0)?,
        url: r.get(1)?,
        title: r.get(2)?,
        avatar_url: r.get(3)?,
        enabled: r.get::<_, i64>(4)? != 0,
        color_index: (r.get::<_, i64>(5)?).max(0) as usize,
        last_synced_at: parse_opt_dt(r.get(6)?),
        last_error: r.get(7)?,
        added_at,
    })
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;

    fn mk_msg(
        handle: &str,
        id: i64,
        posted_at: DateTime<Utc>,
        text: &str,
        canonical_key: &str,
    ) -> RawMessage {
        RawMessage {
            channel_handle: handle.to_string(),
            message_id: id,
            posted_at,
            permalink: format!("https://t.me/{handle}/{id}"),
            text: text.to_string(),
            coupons: vec![],
            price_label: Some("R$ 199".to_string()),
            photo_url: None,
            raw_url: Some(format!("https://www.amazon.com.br/dp/B0TEST?tag={handle}-20")),
            resolved_url: Some(format!("https://www.amazon.com.br/dp/B0TEST?tag={handle}-20")),
            canonical_url: Some("https://www.amazon.com.br/dp/B0TEST".to_string()),
            canonical_key: canonical_key.to_string(),
            store_name: Some("Amazon".to_string()),
            views: Some("1K".to_string()),
        }
    }

    #[test]
    fn reattributes_to_earlier_poster_and_preserves_favorite() {
        let store = Store::open_in_memory().unwrap();
        store.add_channel("nerdofertas", Some("Nerd Ofertas")).unwrap();
        store.add_channel("promotom", Some("Promotom")).unwrap();

        let t0 = DateTime::parse_from_rfc3339("2026-12-07T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let t_later = t0 + Duration::minutes(12);

        // Insert later repost FIRST
        store
            .upsert_raw_messages(&[mk_msg(
                "nerdofertas",
                200,
                t_later,
                "Monitor Gamer LG 27",
                "amazon:amazon.com.br:B0TEST",
            )])
            .unwrap();

        let feed1 = store.load_unified_deals().unwrap();
        assert_eq!(feed1.deals.len(), 1);
        assert_eq!(feed1.deals[0].origin.channel_handle, "nerdofertas");

        // Favorite the deal while nerdofertas is origin
        assert!(store.toggle_favorite("amazon:amazon.com.br:B0TEST").unwrap());

        // Now insert earlier original post from promotom
        store
            .upsert_raw_messages(&[mk_msg(
                "promotom",
                100,
                t0,
                "Monitor Gamer LG 27 UltraGear",
                "amazon:amazon.com.br:B0TEST",
            )])
            .unwrap();

        let feed2 = store.load_unified_deals().unwrap();
        assert_eq!(feed2.deals.len(), 1);
        assert_eq!(feed2.total_raw_messages, 2);
        assert_eq!(feed2.duplicates_removed, 1);

        let deal = &feed2.deals[0];
        assert_eq!(deal.origin.channel_handle, "promotom");
        assert!(deal.is_favorite);
        assert_eq!(deal.reposts.len(), 1);
        assert_eq!(deal.reposts[0].channel_handle, "nerdofertas");
        assert_eq!(deal.reposts[0].delay_secs, 720);

        // Group stats verify originality & avg delay
        let stats = store.compute_channel_stats().unwrap();
        let promo_stat = stats
            .iter()
            .find(|s| s.channel_handle == "promotom")
            .unwrap();
        let nerd_stat = stats
            .iter()
            .find(|s| s.channel_handle == "nerdofertas")
            .unwrap();

        assert_eq!(promo_stat.original_deals, 1);
        assert_eq!(promo_stat.first_to_find, 1);
        assert_eq!(promo_stat.reposts, 0);
        assert!((promo_stat.originality_pct - 100.0).abs() < 0.01);
        assert_eq!(promo_stat.avg_repost_delay_secs, None);

        assert_eq!(nerd_stat.original_deals, 0);
        assert_eq!(nerd_stat.reposts, 1);
        assert!((nerd_stat.originality_pct - 0.0).abs() < 0.01);
        assert_eq!(nerd_stat.avg_repost_delay_secs, Some(720.0));
    }
}
