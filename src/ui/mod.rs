pub mod feed;
pub mod settings;
pub mod stats;

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, Theme, ThemeMode,
    WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AppContext as _, Bounds, ClipboardItem, Context, Entity, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, TaskExt as _, Window, WindowBounds, WindowOptions, div, hsla,
    prelude::FluentBuilder as _, px, size,
};
use tracing::warn;

use crate::alerts::normalize_for_match;
use crate::model::{
    AlertKeyword, AppSettings, Channel, ChannelStats, FeedSummary, NavTab, UnifiedDeal,
};
use crate::store::Store;
use crate::sync::{SyncEvent, SyncService};
use crate::telegram::parse_channel_handle;

pub fn channel_color(color_index: usize, dark: bool) -> Hsla {
    // 8 crisp Telegram-inspired group sender colors (hue, sat, light)
    const PALETTE: [(f32, f32, f32, f32); 8] = [
        (0.58, 0.82, 0.64, 0.45), // Blue
        (0.40, 0.70, 0.56, 0.36), // Emerald
        (0.08, 0.85, 0.62, 0.44), // Amber/Orange
        (0.94, 0.78, 0.66, 0.48), // Rose
        (0.75, 0.76, 0.68, 0.48), // Violet
        (0.52, 0.76, 0.58, 0.38), // Cyan
        (0.14, 0.84, 0.58, 0.40), // Gold
        (0.64, 0.76, 0.68, 0.48), // Indigo
    ];
    let (h, s, l_dark, l_light) = PALETTE[color_index % PALETTE.len()];
    hsla(h, s, if dark { l_dark } else { l_light }, 1.0)
}

pub fn format_relative_time(dt: DateTime<Utc>) -> String {
    let diff = Utc::now().signed_duration_since(dt).num_seconds();
    let clock = dt.with_timezone(&Local).format("%H:%M");
    let rel = if diff < 45 {
        "just now".to_string()
    } else if diff < 3600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86_400 {
        format!("{}h ago", diff / 3600)
    } else {
        format!("{}d ago", diff / 86_400)
    };
    format!("{rel} · {clock}")
}

pub fn short_display_url(url: &str) -> String {
    let stripped = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    if stripped.chars().count() > 74 {
        let prefix: String = stripped.chars().take(71).collect();
        format!("{prefix}...")
    } else {
        stripped.to_string()
    }
}

pub fn format_avg_lag(avg_secs: Option<f64>) -> String {
    match avg_secs {
        None => "—".to_string(),
        Some(v) => {
            let secs = v.round().max(0.0) as i64;
            if secs < 60 {
                format!("{secs}s")
            } else if secs < 3600 {
                format!("{}m {}s", secs / 60, secs % 60)
            } else {
                format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
            }
        }
    }
}

pub fn channel_initial(title: &str, handle: &str) -> String {
    let src = if title.trim().is_empty() {
        handle
    } else {
        title.trim()
    };
    src.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string())
}

pub struct PromogramApp {
    pub store: Store,
    pub sync: Option<SyncService>,
    pub feed_summary: FeedSummary,
    pub channels: Vec<Channel>,
    pub channel_msg_counts: HashMap<String, usize>,
    pub alerts: Vec<AlertKeyword>,
    pub stats: Vec<ChannelStats>,
    pub settings: AppSettings,
    pub active_tab: NavTab,
    pub channel_filter: Option<String>,
    pub only_with_reposts: bool,
    pub search_query: String,
    pub syncing: bool,
    pub status_message: Option<String>,
    pub channel_error: Option<String>,
    pub alert_error: Option<String>,
    pub expanded_reposts: HashSet<String>,
    pub search_input: Entity<InputState>,
    pub channel_url_input: Entity<InputState>,
    pub alert_keyword_input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
    _sync_task: Option<Task<()>>,
    _poll_task: Option<Task<()>>,
}

impl PromogramApp {
    pub fn new_with_store(
        store: Store,
        sync: Option<SyncService>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = store.load_settings().unwrap_or_default();
        Theme::change(
            if settings.dark_mode {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            Some(window),
            cx,
        );

        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Search deals, stores, or coupons...")
        });
        let channel_url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("t.me/promotom, https://t.me/nerdofertas, or @handle")
        });
        let alert_keyword_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("e.g. monitor, rtx 4070, micro-ondas")
        });

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe_in(
            &search_input,
            window,
            |this, state, event, _, cx| {
                if let InputEvent::Change = event {
                    this.search_query = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &channel_url_input,
            window,
            |this, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.submit_add_channel(window, cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &alert_keyword_input,
            window,
            |this, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.submit_add_alert(window, cx);
                }
            },
        ));

        let mut app = Self {
            store,
            sync: sync.clone(),
            feed_summary: FeedSummary::default(),
            channels: Vec::new(),
            channel_msg_counts: HashMap::new(),
            alerts: Vec::new(),
            stats: Vec::new(),
            settings,
            active_tab: NavTab::UnifiedFeed,
            channel_filter: None,
            only_with_reposts: false,
            search_query: String::new(),
            syncing: false,
            status_message: None,
            channel_error: None,
            alert_error: None,
            expanded_reposts: HashSet::new(),
            search_input,
            channel_url_input,
            alert_keyword_input,
            _subscriptions: subscriptions,
            _sync_task: None,
            _poll_task: None,
        };

        app.reload_from_store();

        if let Some(sync_svc) = sync {
            let rx = sync_svc.event_receiver();
            app._sync_task = Some(cx.spawn_in(window, async move |this, cx| {
                while let Ok(event) = rx.recv().await {
                    let ok = this
                        .update_in(cx, |view, window, cx| match event {
                            SyncEvent::SyncStarted { total_channels } => {
                                if total_channels > 0 {
                                    view.syncing = true;
                                    view.status_message = Some(format!(
                                        "Syncing {total_channels} group{}...",
                                        if total_channels == 1 { "" } else { "s" }
                                    ));
                                    cx.notify();
                                }
                            }
                            SyncEvent::ChannelSynced {
                                handle,
                                new_messages,
                                new_alert_deals,
                            } => {
                                view.reload_from_store();
                                if new_messages > 0 {
                                    view.status_message = Some(format!(
                                        "Synced @{handle} (+{new_messages} new)"
                                    ));
                                }
                                if !new_alert_deals.is_empty() {
                                    let preview = new_alert_deals
                                        .iter()
                                        .take(2)
                                        .cloned()
                                        .collect::<Vec<_>>()
                                        .join(" • ");
                                    window.push_notification(
                                        Notification::info(preview).title(format!(
                                            "{} New Alert Match{}",
                                            new_alert_deals.len(),
                                            if new_alert_deals.len() == 1 { "" } else { "es" }
                                        )),
                                        cx,
                                    );
                                }
                                cx.notify();
                            }
                            SyncEvent::ChannelError { handle, error } => {
                                view.reload_from_store();
                                view.status_message =
                                    Some(format!("Error syncing @{handle}: {error}"));
                                cx.notify();
                            }
                            SyncEvent::SyncFinished {
                                total_new_messages,
                                ..
                            } => {
                                view.syncing = false;
                                view.reload_from_store();
                                view.status_message = Some(if total_new_messages > 0 {
                                    format!("Synced · {total_new_messages} new messages")
                                } else {
                                    "Up to date".to_string()
                                });
                                cx.notify();
                            }
                        })
                        .is_ok();
                    if !ok {
                        break;
                    }
                }
            }));

            app.restart_poll_timer(cx);
            if app.channels.iter().any(|c| c.enabled) {
                app.syncing = true;
                sync_svc.request_refresh_all();
            }
        }

        app
    }

    pub fn reload_from_store(&mut self) {
        match self.store.list_channels() {
            Ok(chs) => self.channels = chs,
            Err(err) => warn!("failed to load channels: {err}"),
        }
        match self.store.channel_message_counts() {
            Ok(counts) => self.channel_msg_counts = counts,
            Err(err) => warn!("failed to load channel counts: {err}"),
        }
        match self.store.load_unified_deals() {
            Ok(feed) => self.feed_summary = feed,
            Err(err) => warn!("failed to load unified deals: {err}"),
        }
        match self.store.list_alert_keywords() {
            Ok(alerts) => self.alerts = alerts,
            Err(err) => warn!("failed to load alert keywords: {err}"),
        }
        match self.store.compute_channel_stats() {
            Ok(stats) => self.stats = stats,
            Err(err) => warn!("failed to compute channel stats: {err}"),
        }
        if let Some(ref filter) = self.channel_filter
            && !self.channels.iter().any(|c| &c.handle == filter && c.enabled)
        {
            self.channel_filter = None;
        }
    }

    pub fn restart_poll_timer(&mut self, cx: &mut Context<Self>) {
        self._poll_task = None;
        let interval_secs = self.settings.poll_interval_secs;
        let Some(sync_svc) = self.sync.clone() else {
            return;
        };
        if interval_secs == 0 {
            return;
        }
        self._poll_task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_secs(interval_secs))
                .await;
            let keep_going = this
                .update(cx, |view, _| {
                    if !view.syncing && view.channels.iter().any(|c| c.enabled) {
                        sync_svc.request_refresh_all();
                    }
                })
                .is_ok();
            if !keep_going {
                break;
            }
        }));
    }

    pub fn submit_add_channel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.channel_url_input.read(cx).value().to_string();
        match parse_channel_handle(&raw) {
            Ok(handle) => {
                self.channel_error = None;
                if let Err(err) = self.store.add_channel(&handle, None) {
                    self.channel_error = Some(err.to_string());
                    cx.notify();
                    return;
                }
                self.channel_url_input.update(cx, |state, cx| {
                    state.set_value("", window, cx);
                });
                self.reload_from_store();
                if let Some(ref sync_svc) = self.sync {
                    self.syncing = true;
                    sync_svc.request_refresh_channel(handle.clone());
                }
                self.status_message = Some(format!("Added @{handle}"));
                cx.notify();
            }
            Err(err) => {
                self.channel_error = Some(err.to_string());
                cx.notify();
            }
        }
    }

    pub fn add_sample_channels(&mut self, cx: &mut Context<Self>) {
        self.channel_error = None;
        for handle in ["promotom", "nerdofertas"] {
            if let Err(err) = self.store.add_channel(handle, None) {
                self.channel_error = Some(err.to_string());
            }
        }
        self.reload_from_store();
        if let Some(ref sync_svc) = self.sync {
            self.syncing = true;
            sync_svc.request_refresh_all();
        }
        self.status_message = Some("Added @promotom and @nerdofertas".to_string());
        cx.notify();
    }

    pub fn remove_channel(&mut self, handle: &str, cx: &mut Context<Self>) {
        if let Err(err) = self.store.remove_channel(handle) {
            self.channel_error = Some(err.to_string());
        } else {
            self.reload_from_store();
            self.status_message = Some(format!("Removed @{handle}"));
        }
        cx.notify();
    }

    pub fn toggle_channel(&mut self, handle: &str, enabled: bool, cx: &mut Context<Self>) {
        if let Err(err) = self.store.set_channel_enabled(handle, enabled) {
            self.channel_error = Some(err.to_string());
        } else {
            self.reload_from_store();
            if enabled && let Some(ref sync_svc) = self.sync {
                sync_svc.request_refresh_channel(handle.to_string());
            }
        }
        cx.notify();
    }

    pub fn submit_add_alert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.alert_keyword_input.read(cx).value().to_string();
        let parts: Vec<&str> = raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();

        if parts.is_empty() {
            self.alert_error = Some("Enter one or more keywords (e.g. monitor, rtx 4070).".into());
            cx.notify();
            return;
        }

        self.alert_error = None;
        for part in parts {
            if let Err(err) = self.store.add_alert_keyword(part) {
                self.alert_error = Some(err.to_string());
            }
        }

        self.alert_keyword_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
        });
        self.reload_from_store();
        cx.notify();
    }

    pub fn remove_alert(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Err(err) = self.store.remove_alert_keyword(id) {
            self.alert_error = Some(err.to_string());
        } else {
            self.reload_from_store();
        }
        cx.notify();
    }

    pub fn toggle_alert(&mut self, id: i64, enabled: bool, cx: &mut Context<Self>) {
        if let Err(err) = self.store.set_alert_keyword_enabled(id, enabled) {
            self.alert_error = Some(err.to_string());
        } else {
            self.reload_from_store();
        }
        cx.notify();
    }

    pub fn toggle_favorite(&mut self, canonical_key: &str, cx: &mut Context<Self>) {
        match self.store.toggle_favorite(canonical_key) {
            Ok(_) => {
                self.reload_from_store();
            }
            Err(err) => warn!("failed to toggle favorite: {err}"),
        }
        cx.notify();
    }

    pub fn copy_text_with_toast(
        &mut self,
        value: &str,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(value.to_string()));
        window.push_notification(Notification::success(format!("Copied {label}")), cx);
        cx.notify();
    }

    pub fn set_poll_interval(&mut self, secs: u64, cx: &mut Context<Self>) {
        self.settings.poll_interval_secs = secs;
        let _ = self.store.save_settings(&self.settings);
        self.restart_poll_timer(cx);
        cx.notify();
    }

    pub fn set_resolve_redirects(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.settings.resolve_redirects = enabled;
        let _ = self.store.save_settings(&self.settings);
        cx.notify();
    }

    pub fn set_dark_mode(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.dark_mode = dark;
        let _ = self.store.save_settings(&self.settings);
        Theme::change(
            if dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            Some(window),
            cx,
        );
        cx.notify();
    }

    pub fn clear_cached_messages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(err) = self.store.clear_messages() {
            self.status_message = Some(format!("Failed to clear cache: {err}"));
        } else {
            self.reload_from_store();
            window.push_notification(
                Notification::info("Cleared cached messages. Groups and alerts preserved."),
                cx,
            );
        }
        cx.notify();
    }

    pub fn trigger_refresh(&mut self, cx: &mut Context<Self>) {
        if let Some(ref sync_svc) = self.sync {
            self.syncing = true;
            sync_svc.request_refresh_all();
        } else {
            self.reload_from_store();
        }
        cx.notify();
    }

    pub fn unified_deal_count(&self) -> usize {
        self.feed_summary
            .deals
            .iter()
            .filter(|d| d.origin_enabled)
            .count()
    }

    pub fn alert_deal_count(&self) -> usize {
        self.feed_summary
            .deals
            .iter()
            .filter(|d| d.origin_enabled && !d.matched_alerts.is_empty())
            .count()
    }

    pub fn favorite_deal_count(&self) -> usize {
        self.feed_summary
            .deals
            .iter()
            .filter(|d| d.is_favorite)
            .count()
    }

    pub fn filtered_deals(&self, tab: NavTab) -> Vec<&UnifiedDeal> {
        let q_norm = normalize_for_match(&self.search_query);

        self.feed_summary
            .deals
            .iter()
            .filter(|deal| match tab {
                NavTab::UnifiedFeed => deal.origin_enabled,
                NavTab::Alerts => deal.origin_enabled && !deal.matched_alerts.is_empty(),
                NavTab::Favorites => deal.is_favorite,
                NavTab::GroupStats | NavTab::Settings => false,
            })
            .filter(|deal| {
                if tab == NavTab::UnifiedFeed {
                    if let Some(ref ch) = self.channel_filter
                        && &deal.origin.channel_handle != ch
                    {
                        return false;
                    }
                    if self.only_with_reposts && deal.reposts.is_empty() {
                        return false;
                    }
                }
                true
            })
            .filter(|deal| {
                if q_norm.is_empty() {
                    return true;
                }
                let mut hay = String::new();
                hay.push_str(&deal.origin.text);
                hay.push(' ');
                hay.push_str(&deal.origin_channel_title);
                hay.push(' ');
                hay.push_str(&deal.origin.channel_handle);
                if let Some(ref store) = deal.origin.store_name {
                    hay.push(' ');
                    hay.push_str(store);
                }
                if let Some(ref url) = deal.origin.canonical_url {
                    hay.push(' ');
                    hay.push_str(url);
                }
                for c in &deal.origin.coupons {
                    hay.push(' ');
                    hay.push_str(c);
                }
                normalize_for_match(&hay).contains(&q_norm)
            })
            .collect()
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.theme().is_dark();
        let unified_count = self.unified_deal_count();
        let alert_count = self.alert_deal_count();
        let fav_count = self.favorite_deal_count();

        let original_by_handle: HashMap<&str, usize> = self
            .stats
            .iter()
            .map(|s| (s.channel_handle.as_str(), s.original_deals))
            .collect();

        let nav_item = |id: &'static str,
                        label: &'static str,
                        icon: IconName,
                        tab: NavTab,
                        badge_count: Option<usize>,
                        highlight_accent: bool| {
            let active = self.active_tab == tab;
            let mut btn = Button::new(id)
                .w_full()
                .justify_start()
                .icon(icon)
                .label(match badge_count {
                    Some(n) => SharedString::from(format!("{label} ({n})")),
                    None => SharedString::from(label),
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.active_tab = tab;
                    cx.notify();
                }));
            btn = if active {
                btn.primary()
            } else if highlight_accent {
                btn.warning()
            } else {
                btn.ghost()
            };
            btn
        };

        v_flex()
            .w(px(240.))
            .h_full()
            .flex_shrink_0()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .p_3()
            .gap_3()
            .child(
                v_flex()
                    .gap_0p5()
                    .px_1()
                    .pb_2()
                    .border_b_1()
                    .border_color(cx.theme().sidebar_border)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .w(px(28.))
                                    .h(px(28.))
                                    .rounded(px(8.))
                                    .bg(cx.theme().primary)
                                    .text_color(cx.theme().primary_foreground)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_sm()
                                    .font_weight(gpui_kit::FontWeight::BOLD)
                                    .child("P"),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(gpui_kit::FontWeight::BOLD)
                                    .text_color(cx.theme().sidebar_foreground)
                                    .child("Promogram"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Unified Telegram Deals"),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(nav_item(
                        "nav-feed",
                        "Unified Feed",
                        IconName::Inbox,
                        NavTab::UnifiedFeed,
                        Some(unified_count),
                        false,
                    ))
                    .child(nav_item(
                        "nav-alerts",
                        "Alerts",
                        IconName::Bell,
                        NavTab::Alerts,
                        Some(alert_count),
                        alert_count > 0 && self.active_tab != NavTab::Alerts,
                    ))
                    .child(nav_item(
                        "nav-favorites",
                        "Favorites",
                        IconName::Star,
                        NavTab::Favorites,
                        Some(fav_count),
                        false,
                    ))
                    .child(nav_item(
                        "nav-stats",
                        "Group Stats",
                        IconName::ChartPie,
                        NavTab::GroupStats,
                        None,
                        false,
                    ))
                    .child(nav_item(
                        "nav-settings",
                        "Settings",
                        IconName::Settings,
                        NavTab::Settings,
                        None,
                        false,
                    )),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().sidebar_border)
                    .gap_1()
                    .child(
                        h_flex()
                            .justify_between()
                            .px_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().muted_foreground)
                                    .child("GROUPS (1ST POSTS)"),
                            )
                            .when(self.channel_filter.is_some(), |this| {
                                this.child(
                                    Button::new("btn-clear-group-filter")
                                        .xsmall()
                                        .ghost()
                                        .label("All")
                                        .on_click(cx.listener(|view, _, _, cx| {
                                            view.channel_filter = None;
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .children(self.channels.iter().filter(|c| c.enabled).map(|ch| {
                                        let handle = ch.handle.clone();
                                        let selected = self.channel_filter.as_deref() == Some(&handle);
                                        let orig_count = original_by_handle
                                            .get(handle.as_str())
                                            .copied()
                                            .unwrap_or(0);
                                        let dot_color = channel_color(ch.color_index, dark);
                                        div()
                                            .id(SharedString::from(format!("sidebar-group-{handle}")))
                                            .px_2()
                                            .py_1p5()
                                            .rounded(px(6.))
                                            .cursor_pointer()
                                            .bg(if selected {
                                                cx.theme().sidebar_accent
                                            } else {
                                                cx.theme().transparent
                                            })
                                            .hover(|s| s.bg(cx.theme().sidebar_accent))
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.active_tab = NavTab::UnifiedFeed;
                                                if view.channel_filter.as_deref() == Some(&handle) {
                                                    view.channel_filter = None;
                                                } else {
                                                    view.channel_filter = Some(handle.clone());
                                                }
                                                cx.notify();
                                            }))
                                            .child(
                                                h_flex()
                                                    .justify_between()
                                                    .gap_2()
                                                    .child(
                                                        h_flex()
                                                            .gap_2()
                                                            .min_w_0()
                                                            .child(
                                                                div()
                                                                    .w(px(9.))
                                                                    .h(px(9.))
                                                                    .rounded_full()
                                                                    .flex_shrink_0()
                                                                    .bg(dot_color),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .truncate()
                                                                    .text_color(cx.theme().sidebar_foreground)
                                                                    .child(format!("@{}", ch.handle)),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(cx.theme().muted_foreground)
                                                            .child(orig_count.to_string()),
                                                    ),
                                            )
                                    }))
                                    .when(!self.channels.iter().any(|c| c.enabled), |this| {
                                        this.child(
                                            div()
                                                .px_2()
                                                .py_2()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child("No active groups yet."),
                                        )
                                    }),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().sidebar_border)
                    .gap_2()
                    .when_some(self.status_message.as_ref(), |this, msg| {
                        this.child(
                            div()
                                .px_1()
                                .text_xs()
                                .truncate()
                                .text_color(cx.theme().muted_foreground)
                                .child(msg.clone()),
                        )
                    })
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("btn-refresh")
                                    .flex_1()
                                    .small()
                                    .secondary()
                                    .icon(Icon::new(IconName::RefreshCw))
                                    .label(if self.syncing { "Syncing..." } else { "Refresh" })
                                    .disabled(self.syncing)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.trigger_refresh(cx);
                                    })),
                            )
                            .child(
                                Button::new("btn-theme")
                                    .small()
                                    .outline()
                                    .icon(if dark { IconName::Sun } else { IconName::Moon })
                                    .tooltip(if dark {
                                        "Switch to light theme"
                                    } else {
                                        "Switch to dark theme"
                                    })
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        let next = !view.settings.dark_mode;
                                        view.set_dark_mode(next, window, cx);
                                    })),
                            ),
                    ),
            )
    }
}

impl Render for PromogramApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_sidebar(cx))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .child(match self.active_tab {
                        NavTab::UnifiedFeed => {
                            self.render_feed_view(NavTab::UnifiedFeed, cx).into_any_element()
                        }
                        NavTab::Alerts => {
                            self.render_feed_view(NavTab::Alerts, cx).into_any_element()
                        }
                        NavTab::Favorites => {
                            self.render_feed_view(NavTab::Favorites, cx).into_any_element()
                        }
                        NavTab::GroupStats => self.render_stats_view(cx).into_any_element(),
                        NavTab::Settings => self.render_settings_view(cx).into_any_element(),
                    }),
            )
    }
}

pub fn run_desktop_app(store: Store) {
    let sync = match SyncService::start(store.clone()) {
        Ok(svc) => Some(svc),
        Err(err) => {
            warn!("failed to start background sync service: {err}");
            None
        }
    };

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1220.), px(820.)),
                    cx,
                ))),
                ..Default::default()
            };
            let store = store.clone();
            let sync = sync.clone();
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| PromogramApp::new_with_store(store, sync, window, cx))
            })
            .detach_and_log_err(cx);
        });
}
