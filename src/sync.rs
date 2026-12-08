use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use futures::stream::{self, StreamExt};
use reqwest::redirect::Policy;
use tokio::runtime::Runtime;
use tracing::{debug, warn};

use crate::alerts::match_keywords;
use crate::model::RawMessage;
use crate::store::Store;
use crate::telegram::fetch_channel_messages;
use crate::url_canon::{ResolvedUrl, canonicalize_url, is_already_direct_product, resolve_url_redirects};

pub const DEFAULT_TELEGRAM_BASE_URL: &str = "https://t.me";

#[derive(Debug, Clone)]
pub enum SyncCommand {
    RefreshAll,
    RefreshChannel(String),
}

#[derive(Debug, Clone)]
pub enum SyncEvent {
    SyncStarted {
        total_channels: usize,
    },
    ChannelSynced {
        handle: String,
        new_messages: usize,
        new_alert_deals: Vec<String>,
    },
    ChannelError {
        handle: String,
        error: String,
    },
    SyncFinished {
        total_new_messages: usize,
        new_alert_count: usize,
    },
}

#[derive(Debug, Clone)]
pub struct ChannelSyncOutcome {
    pub handle: String,
    pub new_messages: usize,
    pub new_alert_deals: Vec<String>,
}

#[derive(Clone)]
pub struct SyncService {
    runtime: Arc<Runtime>,
    cmd_tx: async_channel::Sender<SyncCommand>,
    event_rx: async_channel::Receiver<SyncEvent>,
}

impl SyncService {
    pub fn start(store: Store) -> Result<Self> {
        Self::start_with_base_url(store, DEFAULT_TELEGRAM_BASE_URL.to_string())
    }

    pub fn start_with_base_url(store: Store, telegram_base_url: String) -> Result<Self> {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .thread_name("promogram-sync")
                .build()?,
        );

        let http_client = build_http_client(true)?;
        let redirect_client = build_http_client(false)?;

        let (cmd_tx, cmd_rx) = async_channel::unbounded::<SyncCommand>();
        let (event_tx, event_rx) = async_channel::unbounded::<SyncEvent>();

        let rt_clone = Arc::clone(&runtime);
        rt_clone.spawn(async move {
            while let Ok(cmd) = cmd_rx.recv().await {
                if matches!(cmd, SyncCommand::RefreshAll) {
                    // Coalesce redundant RefreshAll commands queued together
                    while cmd_rx.try_recv().is_ok() {}
                }

                let handles: Vec<String> = match cmd {
                    SyncCommand::RefreshAll => match store.list_channels() {
                        Ok(chs) => chs
                            .into_iter()
                            .filter(|c| c.enabled)
                            .map(|c| c.handle)
                            .collect(),
                        Err(err) => {
                            warn!("failed to list channels for sync: {err}");
                            Vec::new()
                        }
                    },
                    SyncCommand::RefreshChannel(h) => vec![h],
                };

                let _ = event_tx
                    .send(SyncEvent::SyncStarted {
                        total_channels: handles.len(),
                    })
                    .await;

                let mut total_new_messages = 0usize;
                let mut new_alert_count = 0usize;

                for handle in handles {
                    match sync_channel_with_clients(
                        &store,
                        &http_client,
                        &redirect_client,
                        &telegram_base_url,
                        &handle,
                    )
                    .await
                    {
                        Ok(outcome) => {
                            total_new_messages += outcome.new_messages;
                            new_alert_count += outcome.new_alert_deals.len();
                            let _ = event_tx
                                .send(SyncEvent::ChannelSynced {
                                    handle: outcome.handle,
                                    new_messages: outcome.new_messages,
                                    new_alert_deals: outcome.new_alert_deals,
                                })
                                .await;
                        }
                        Err(err) => {
                            let err_msg = err.to_string();
                            let _ = store.update_channel_sync_status(
                                &handle,
                                None,
                                None,
                                Some(&err_msg),
                            );
                            let _ = event_tx
                                .send(SyncEvent::ChannelError {
                                    handle,
                                    error: err_msg,
                                })
                                .await;
                        }
                    }
                }

                let _ = event_tx
                    .send(SyncEvent::SyncFinished {
                        total_new_messages,
                        new_alert_count,
                    })
                    .await;
            }
        });

        Ok(Self {
            runtime,
            cmd_tx,
            event_rx,
        })
    }

    pub fn request_refresh_all(&self) {
        let _ = self.cmd_tx.try_send(SyncCommand::RefreshAll);
    }

    pub fn request_refresh_channel(&self, handle: impl Into<String>) {
        let _ = self
            .cmd_tx
            .try_send(SyncCommand::RefreshChannel(handle.into()));
    }

    pub fn event_receiver(&self) -> async_channel::Receiver<SyncEvent> {
        self.event_rx.clone()
    }

    pub fn runtime(&self) -> &Arc<Runtime> {
        &self.runtime
    }
}

pub fn build_http_client(follow_redirects: bool) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .connect_timeout(std::time::Duration::from_secs(6));
    if !follow_redirects {
        builder = builder.redirect(Policy::none());
    }
    Ok(builder.build()?)
}

/// Sync a single channel using provided reqwest clients and Telegram base URL.
/// Used both by `SyncService` and end-to-end integration tests / CLI preview.
pub async fn sync_channel_with_clients(
    store: &Store,
    http_client: &reqwest::Client,
    redirect_client: &reqwest::Client,
    telegram_base_url: &str,
    handle: &str,
) -> Result<ChannelSyncOutcome> {
    let clean_handle = handle.trim_start_matches('@').to_ascii_lowercase();
    let existing_count = store.channel_message_count(&clean_handle)?;
    let pages = if existing_count == 0 { 2 } else { 1 };

    let page = fetch_channel_messages(http_client, telegram_base_url, &clean_handle, pages).await?;

    let settings = store.load_settings()?;
    let prev_keys = store.list_known_canonical_keys()?;
    let keywords = store.list_alert_keywords_raw()?;

    // Collect primary URLs needing network redirect resolution
    let mut resolved_map: HashMap<String, ResolvedUrl> = HashMap::new();
    let mut to_resolve: Vec<String> = Vec::new();
    let mut queued = HashSet::new();

    for msg in &page.messages {
        if let Some(primary) = msg.candidate_urls.first() {
            if let Some(cached) = store.get_resolved_url(primary)? {
                resolved_map.insert(primary.clone(), cached);
            } else if !settings.resolve_redirects || is_already_direct_product(primary) {
                let canon = canonicalize_url(primary);
                let direct = ResolvedUrl {
                    raw_url: primary.clone(),
                    resolved_url: primary.clone(),
                    canonical_url: canon.canonical_url,
                    canonical_key: canon.dedup_key,
                    store_name: canon.store_name,
                };
                if is_already_direct_product(primary) {
                    let _ = store.upsert_resolved_url(&direct);
                }
                resolved_map.insert(primary.clone(), direct);
            } else if queued.insert(primary.clone()) {
                to_resolve.push(primary.clone());
            }
        }
    }

    if !to_resolve.is_empty() {
        debug!("resolving {} affiliate URLs for @{}", to_resolve.len(), clean_handle);
        let client_ref = redirect_client;
        let fetched: Vec<ResolvedUrl> = stream::iter(to_resolve)
            .map(|raw| async move { resolve_url_redirects(client_ref, &raw).await })
            .buffer_unordered(6)
            .collect()
            .await;

        for item in fetched {
            let _ = store.upsert_resolved_url(&item);
            resolved_map.insert(item.raw_url.clone(), item);
        }
    }

    let mut raw_messages = Vec::with_capacity(page.messages.len());
    let mut new_alert_deals = Vec::new();
    let mut alerted_keys = HashSet::new();

    for msg in page.messages {
        let primary = msg.candidate_urls.first().cloned();
        let resolved = primary.as_ref().and_then(|u| resolved_map.get(u));

        let (resolved_url, canonical_url, canonical_key, store_name) = match resolved {
            Some(r) => (
                Some(r.resolved_url.clone()),
                Some(r.canonical_url.clone()),
                r.canonical_key.clone(),
                r.store_name.clone(),
            ),
            None => (
                None,
                None,
                format!("msg:{}:{}", msg.channel_handle, msg.message_id),
                None,
            ),
        };

        if !prev_keys.contains(&canonical_key) && alerted_keys.insert(canonical_key.clone()) {
            let hits = match_keywords(
                &msg.text,
                canonical_url.as_deref(),
                store_name.as_deref(),
                &keywords,
            );
            if !hits.is_empty() {
                let first_line = msg
                    .text
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("Deal match")
                    .chars()
                    .take(80)
                    .collect::<String>();
                new_alert_deals.push(format!("[{}] {}", hits.join(", "), first_line));
            }
        }

        raw_messages.push(RawMessage {
            channel_handle: msg.channel_handle,
            message_id: msg.message_id,
            posted_at: msg.posted_at,
            permalink: msg.permalink,
            text: msg.text,
            coupons: msg.coupons,
            price_label: msg.price_label,
            photo_url: msg.photo_url,
            raw_url: primary,
            resolved_url,
            canonical_url,
            canonical_key,
            store_name,
            views: msg.views,
        });
    }

    let new_messages = store.upsert_raw_messages(&raw_messages)?;
    store.update_channel_sync_status(
        &clean_handle,
        Some(&page.title),
        page.avatar_url.as_deref(),
        None,
    )?;

    Ok(ChannelSyncOutcome {
        handle: clean_handle,
        new_messages,
        new_alert_deals,
    })
}
