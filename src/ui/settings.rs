use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div,
    prelude::FluentBuilder as _, px,
};

use crate::ui::{PromogramApp, channel_color, channel_initial, format_relative_time};

impl PromogramApp {
    pub fn render_settings_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.theme().is_dark();

        v_flex()
            .id("settings-view")
            .test_support()
            .size_full()
            .child(
                v_flex()
                    .px_5()
                    .py_3()
                    .gap_0p5()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child("Settings"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Manage public Telegram promotion groups, keyword alerts, link resolution, and sync cadence."),
                    ),
            )
            .child(
                v_flex()
                    .id("settings-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p_5()
                    .gap_5()
                    // Section 1: Public Telegram Groups
                    .child(
                        v_flex()
                            .p_4()
                            .gap_3()
                            .rounded(px(12.))
                            .bg(cx.theme().group_box)
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::BOLD)
                                            .child("Public Telegram Groups"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Enter public channel URLs like t.me/promotom or t.me/nerdofertas (no Telegram login required)."),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        Input::new(&self.channel_url_input)
                                            .id("channel-url-input")
                                            .aria_label("Public Telegram channel URL")
                                            .cleanable(true)
                                            .flex_1(),
                                    )
                                    .child(
                                        Button::new("btn-add-channel")
                                            .primary()
                                            .icon(IconName::Plus)
                                            .label("Add Group")
                                            .on_click(cx.listener(|view, _, window, cx| {
                                                view.submit_add_channel(window, cx);
                                            })),
                                    ),
                            )
                            .when_some(self.channel_error.as_ref(), |this, err| {
                                this.child(
                                    h_flex()
                                        .id("channel-error")
                                        .test_support()
                                        .aria_label(SharedString::from(err.clone()))
                                        .gap_2()
                                        .p_2p5()
                                        .rounded(px(8.))
                                        .bg(cx.theme().danger.alpha(0.14))
                                        .border_1()
                                        .border_color(cx.theme().danger.alpha(0.45))
                                        .child(
                                            Icon::new(IconName::CircleAlert)
                                                .small()
                                                .text_color(cx.theme().danger),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().danger)
                                                .child(err.clone()),
                                        ),
                                )
                            })
                            .when(self.channels.is_empty(), |this| {
                                this.child(
                                    h_flex()
                                        .justify_between()
                                        .p_3()
                                        .rounded(px(8.))
                                        .bg(cx.theme().secondary)
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child("No groups configured yet."),
                                        )
                                        .child(
                                            Button::new("btn-settings-add-samples")
                                                .small()
                                                .outline()
                                                .label("Add @promotom & @nerdofertas")
                                                .on_click(cx.listener(|view, _, _, cx| {
                                                    view.add_sample_channels(cx);
                                                })),
                                        ),
                                )
                            })
                            .children(self.channels.iter().map(|ch| {
                                let handle = ch.handle.clone();
                                let handle_toggle = ch.handle.clone();
                                let handle_remove = ch.handle.clone();
                                let msg_count = self
                                    .channel_msg_counts
                                    .get(&ch.handle)
                                    .copied()
                                    .unwrap_or(0);
                                let color = channel_color(ch.color_index, dark);
                                let initial = channel_initial(&ch.title, &ch.handle);
                                let sync_label = match (&ch.last_error, ch.last_synced_at) {
                                    (Some(err), _) => format!("Error: {err}"),
                                    (None, Some(ts)) => {
                                        format!("{msg_count} msgs · synced {}", format_relative_time(ts))
                                    }
                                    (None, None) => format!("{msg_count} msgs · pending sync"),
                                };

                                h_flex()
                                    .id(SharedString::from(format!("channel-row-{handle}")))
                                    .test_support()
                                    .aria_label(SharedString::from(format!("@{handle}")))
                                    .justify_between()
                                    .gap_3()
                                    .p_2p5()
                                    .rounded(px(8.))
                                    .bg(cx.theme().secondary)
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .child(
                                        h_flex()
                                            .gap_2p5()
                                            .min_w_0()
                                            .flex_1()
                                            .child(
                                                div()
                                                    .w(px(30.))
                                                    .h(px(30.))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(color)
                                                    .text_color(gpui_kit::white())
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_xs()
                                                    .font_weight(FontWeight::BOLD)
                                                    .child(initial),
                                            )
                                            .child(
                                                v_flex()
                                                    .min_w_0()
                                                    .child(
                                                        h_flex()
                                                            .gap_2()
                                                            .items_center()
                                                            .child(
                                                                div()
                                                                    .text_sm()
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .child(ch.title.clone()),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(cx.theme().muted_foreground)
                                                                    .child(format!("@{handle}")),
                                                            )
                                                            .when(ch.last_error.is_some(), |r| {
                                                                r.child(
                                                                    Tag::danger()
                                                                        .small()
                                                                        .child("Sync Error"),
                                                                )
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .truncate()
                                                            .text_color(cx.theme().muted_foreground)
                                                            .child(sync_label),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                Switch::new(SharedString::from(format!(
                                                    "toggle-channel-{handle}"
                                                )))
                                                .accessibility_label(SharedString::from(format!(
                                                    "Enable @{handle}"
                                                )))
                                                .checked(ch.enabled)
                                                .on_change(cx.listener(
                                                    move |view, checked, _, cx| {
                                                        view.toggle_channel(
                                                            &handle_toggle,
                                                            *checked,
                                                            cx,
                                                        );
                                                    },
                                                )),
                                            )
                                            .child(
                                                Button::new(SharedString::from(format!(
                                                    "remove-channel-{handle}"
                                                )))
                                                .xsmall()
                                                .danger()
                                                .ghost()
                                                .icon(IconName::Delete)
                                                .tooltip("Remove group")
                                                .on_click(cx.listener(move |view, _, _, cx| {
                                                    view.remove_channel(&handle_remove, cx);
                                                })),
                                            ),
                                    )
                            })),
                    )
                    // Section 2: Keyword Alerts
                    .child(
                        v_flex()
                            .p_4()
                            .gap_3()
                            .rounded(px(12.))
                            .bg(cx.theme().group_box)
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::BOLD)
                                            .child("Keyword Alerts"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Deals matching any enabled keyword (accent & case insensitive) are automatically routed into the Alerts feed."),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        Input::new(&self.alert_keyword_input)
                                            .id("alert-keyword-input")
                                            .aria_label("Keyword alert")
                                            .cleanable(true)
                                            .flex_1(),
                                    )
                                    .child(
                                        Button::new("btn-add-alert")
                                            .primary()
                                            .icon(IconName::Plus)
                                            .label("Add Alert")
                                            .on_click(cx.listener(|view, _, window, cx| {
                                                view.submit_add_alert(window, cx);
                                            })),
                                    ),
                            )
                            .when_some(self.alert_error.as_ref(), |this, err| {
                                this.child(
                                    div()
                                        .id("alert-error")
                                        .test_support()
                                        .text_xs()
                                        .text_color(cx.theme().danger)
                                        .child(err.clone()),
                                )
                            })
                            .when(self.alerts.is_empty(), |this| {
                                this.child(
                                    div()
                                        .p_3()
                                        .rounded(px(8.))
                                        .bg(cx.theme().secondary)
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("No keyword alerts yet. Add keywords like \"monitor\", \"rtx\", or \"ps5\"."),
                                )
                            })
                            .children(self.alerts.iter().map(|kw| {
                                let kw_id = kw.id;
                                h_flex()
                                    .id(SharedString::from(format!("alert-row-{kw_id}")))
                                    .test_support()
                                    .aria_label(SharedString::from(kw.keyword.clone()))
                                    .justify_between()
                                    .gap_3()
                                    .p_2p5()
                                    .rounded(px(8.))
                                    .bg(cx.theme().secondary)
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                Icon::new(IconName::Bell)
                                                    .small()
                                                    .text_color(if kw.enabled {
                                                        cx.theme().warning
                                                    } else {
                                                        cx.theme().muted_foreground
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(kw.keyword.clone()),
                                            )
                                            .child(
                                                Tag::secondary()
                                                    .small()
                                                    .child(format!("{} matches", kw.match_count)),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                Switch::new(SharedString::from(format!(
                                                    "toggle-alert-{kw_id}"
                                                )))
                                                .accessibility_label(SharedString::from(format!(
                                                    "Enable alert {}",
                                                    kw.keyword
                                                )))
                                                .checked(kw.enabled)
                                                .on_change(cx.listener(
                                                    move |view, checked, _, cx| {
                                                        view.toggle_alert(kw_id, *checked, cx);
                                                    },
                                                )),
                                            )
                                            .child(
                                                Button::new(SharedString::from(format!(
                                                    "remove-alert-{kw_id}"
                                                )))
                                                .xsmall()
                                                .danger()
                                                .ghost()
                                                .icon(IconName::Delete)
                                                .tooltip("Remove keyword alert")
                                                .on_click(cx.listener(move |view, _, _, cx| {
                                                    view.remove_alert(kw_id, cx);
                                                })),
                                            ),
                                    )
                            })),
                    )
                    // Section 3: Sync & Appearance
                    .child(
                        v_flex()
                            .p_4()
                            .gap_3()
                            .rounded(px(12.))
                            .bg(cx.theme().group_box)
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .child("Sync & Appearance"),
                            )
                            .child(
                                h_flex()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        v_flex()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child("Auto-refresh interval"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("How often Promogram polls enabled groups for new deals."),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_1p5()
                                            .children([(0u64, "Manual"), (30, "30s"), (60, "60s"), (120, "2m"), (300, "5m")].into_iter().map(
                                                |(secs, label)| {
                                                    let active = self.settings.poll_interval_secs == secs;
                                                    let mut btn = Button::new(SharedString::from(
                                                        format!("poll-interval-{secs}"),
                                                    ))
                                                    .small()
                                                    .label(label)
                                                    .on_click(cx.listener(move |view, _, _, cx| {
                                                        view.set_poll_interval(secs, cx);
                                                    }));
                                                    if active {
                                                        btn = btn.primary();
                                                    } else {
                                                        btn = btn.outline();
                                                    }
                                                    btn
                                                },
                                            )),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        v_flex()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child("Resolve shortened affiliate links"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("Follows cutt.ly, meli.la, ofertou.ai, and group shorteners to reveal and match underlying products."),
                                            ),
                                    )
                                    .child(
                                        Switch::new("toggle-resolve-redirects")
                                            .accessibility_label("Resolve shortened affiliate links")
                                            .checked(self.settings.resolve_redirects)
                                            .on_change(cx.listener(|view, checked, _, cx| {
                                                view.set_resolve_redirects(*checked, cx);
                                            })),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        v_flex()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child("Theme"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("Switch between dark and light desktop appearance."),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_1p5()
                                            .child({
                                                let btn = Button::new("btn-theme-dark")
                                                    .small()
                                                    .icon(IconName::Moon)
                                                    .label("Dark")
                                                    .on_click(cx.listener(|view, _, window, cx| {
                                                        view.set_dark_mode(true, window, cx);
                                                    }));
                                                if self.settings.dark_mode {
                                                    btn.primary()
                                                } else {
                                                    btn.outline()
                                                }
                                            })
                                            .child({
                                                let btn = Button::new("btn-theme-light")
                                                    .small()
                                                    .icon(IconName::Sun)
                                                    .label("Light")
                                                    .on_click(cx.listener(|view, _, window, cx| {
                                                        view.set_dark_mode(false, window, cx);
                                                    }));
                                                if !self.settings.dark_mode {
                                                    btn.primary()
                                                } else {
                                                    btn.outline()
                                                }
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .justify_between()
                                    .gap_3()
                                    .pt_2()
                                    .border_t_1()
                                    .border_color(cx.theme().border)
                                    .child(
                                        v_flex()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child("Local SQLite Database"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .truncate()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(
                                                        self.store
                                                            .db_path()
                                                            .map(|p| p.display().to_string())
                                                            .unwrap_or_else(|| "In-memory database".to_string()),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        Button::new("btn-clear-messages")
                                            .small()
                                            .danger()
                                            .outline()
                                            .label("Clear Cached Messages")
                                            .on_click(cx.listener(|view, _, window, cx| {
                                                view.clear_cached_messages(window, cx);
                                            })),
                                    ),
                            ),
                    ),
            )
    }
}
