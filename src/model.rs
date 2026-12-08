use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const CHANNEL_PALETTE_SIZE: usize = 8;

/// Deterministic 0..8 color index from a lowercase channel handle.
pub fn channel_color_index(handle: &str) -> usize {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in handle.to_ascii_lowercase().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    (hash as usize) % CHANNEL_PALETTE_SIZE
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Channel {
    pub handle: String,
    pub url: String,
    pub title: String,
    pub avatar_url: Option<String>,
    pub enabled: bool,
    pub color_index: usize,
    pub last_synced_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub added_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RawMessage {
    pub channel_handle: String,
    pub message_id: i64,
    pub posted_at: DateTime<Utc>,
    pub permalink: String,
    pub text: String,
    pub coupons: Vec<String>,
    pub price_label: Option<String>,
    pub photo_url: Option<String>,
    pub raw_url: Option<String>,
    pub resolved_url: Option<String>,
    pub canonical_url: Option<String>,
    pub canonical_key: String,
    pub store_name: Option<String>,
    pub views: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RepostEntry {
    pub channel_handle: String,
    pub channel_title: String,
    pub color_index: usize,
    pub posted_at: DateTime<Utc>,
    pub delay_secs: i64,
    pub permalink: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UnifiedDeal {
    pub canonical_key: String,
    pub origin: RawMessage,
    pub origin_channel_title: String,
    pub origin_color_index: usize,
    pub origin_enabled: bool,
    pub reposts: Vec<RepostEntry>,
    pub is_favorite: bool,
    pub favorited_at: Option<DateTime<Utc>>,
    pub matched_alerts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChannelStats {
    pub channel_handle: String,
    pub channel_title: String,
    pub color_index: usize,
    pub enabled: bool,
    pub original_deals: usize,
    pub first_to_find: usize,
    pub reposts: usize,
    pub total_messages: usize,
    pub originality_pct: f64,
    pub avg_repost_delay_secs: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AlertKeyword {
    pub id: i64,
    pub keyword: String,
    pub normalized: String,
    pub enabled: bool,
    pub match_count: usize,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppSettings {
    /// 0 means manual refresh only.
    pub poll_interval_secs: u64,
    pub resolve_redirects: bool,
    pub dark_mode: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            poll_interval_secs: 60,
            resolve_redirects: true,
            dark_mode: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NavTab {
    UnifiedFeed,
    Alerts,
    Favorites,
    GroupStats,
    Settings,
}

#[derive(Debug, Clone, Default)]
pub struct FeedSummary {
    pub deals: Vec<UnifiedDeal>,
    pub total_raw_messages: usize,
    pub duplicates_removed: usize,
}

pub fn format_delay_short(delay_secs: i64) -> String {
    let secs = delay_secs.max(0);
    if secs < 60 {
        format!("+{secs}s")
    } else if secs < 3600 {
        format!("+{}m", secs / 60)
    } else if secs < 86_400 {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        if m == 0 {
            format!("+{h}h")
        } else {
            format!("+{h}h{m}m")
        }
    } else {
        format!("+{}d", secs / 86_400)
    }
}
