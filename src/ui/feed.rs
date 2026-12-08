use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div,
    prelude::FluentBuilder as _, px,
};

use crate::model::{NavTab, UnifiedDeal, format_delay_short};
use crate::ui::{
    PromogramApp, channel_color, channel_initial, format_relative_time, short_display_url,
};

impl PromogramApp {
    pub fn render_feed_view(&self, tab: NavTab, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.theme().is_dark();
        let deal_cards: Vec<AnyElement> = self
            .filtered_deals(tab)
            .into_iter()
            .map(|deal| self.render_deal_card(deal, dark, cx).into_any_element())
            .collect();
        let deal_count = deal_cards.len();

        let heading = match tab {
            NavTab::UnifiedFeed => "Unified Deal Feed",
            NavTab::Alerts => "Keyword Alert Feed",
            NavTab::Favorites => "Favorite Deals",
            _ => "",
        };

        let summary_text: SharedString = match tab {
            NavTab::UnifiedFeed => format!(
                "{} unique deal{} · {} repost{} merged",
                self.unified_deal_count(),
                if self.unified_deal_count() == 1 { "" } else { "s" },
                self.feed_summary.duplicates_removed,
                if self.feed_summary.duplicates_removed == 1 {
                    ""
                } else {
                    "s"
                }
            )
            .into(),
            NavTab::Alerts => format!(
                "{deal_count} matching deal{} across {} keyword{}",
                if deal_count == 1 { "" } else { "s" },
                self.alerts.iter().filter(|a| a.enabled).count(),
                if self.alerts.iter().filter(|a| a.enabled).count() == 1 {
                    ""
                } else {
                    "s"
                }
            )
            .into(),
            NavTab::Favorites => format!(
                "{deal_count} saved favorite{}",
                if deal_count == 1 { "" } else { "s" }
            )
            .into(),
            _ => SharedString::default(),
        };

        v_flex()
            .size_full()
            .child(
                v_flex()
                    .px_5()
                    .py_3()
                    .gap_2p5()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .child(
                        h_flex()
                            .justify_between()
                            .gap_3()
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_lg()
                                            .font_weight(FontWeight::BOLD)
                                            .child(heading),
                                    )
                                    .child(
                                        div()
                                            .id("feed-summary")
                                            .test_support()
                                            .aria_label(summary_text.clone())
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(summary_text),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        Input::new(&self.search_input)
                                            .id("search-input")
                                            .aria_label("Search deals")
                                            .cleanable(true)
                                            .prefix(Icon::new(IconName::Search).small())
                                            .w(px(280.)),
                                    )
                                    .when(tab == NavTab::UnifiedFeed, |this| {
                                        let active = self.only_with_reposts;
                                        let mut btn = Button::new("btn-reposted-only")
                                            .small()
                                            .label("Reposted only")
                                            .on_click(cx.listener(|view, _, _, cx| {
                                                view.only_with_reposts = !view.only_with_reposts;
                                                cx.notify();
                                            }));
                                        btn = if active { btn.primary() } else { btn.outline() };
                                        this.child(btn)
                                    })
                                    .when_some(
                                        (tab == NavTab::UnifiedFeed)
                                            .then_some(self.channel_filter.as_ref())
                                            .flatten(),
                                        |this, handle| {
                                            this.child(
                                                Button::new("btn-active-channel-chip")
                                                    .small()
                                                    .secondary()
                                                    .icon(IconName::Close)
                                                    .label(format!("Origin: @{handle}"))
                                                    .on_click(cx.listener(|view, _, _, cx| {
                                                        view.channel_filter = None;
                                                        cx.notify();
                                                    })),
                                            )
                                        },
                                    ),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .id("feed-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p_5()
                    .gap_3()
                    .children(deal_cards)
                    .when(deal_count == 0, |this| {
                        this.child(self.render_feed_empty_state(tab, cx))
                    }),
            )
    }

    fn render_deal_card(
        &self,
        deal: &UnifiedDeal,
        dark: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let sender_color = channel_color(deal.origin_color_index, dark);
        let initial = channel_initial(&deal.origin_channel_title, &deal.origin.channel_handle);
        let time_str = format_relative_time(deal.origin.posted_at);

        let key = deal.canonical_key.clone();
        let clean_url = deal
            .origin
            .canonical_url
            .clone()
            .or_else(|| deal.origin.resolved_url.clone())
            .or_else(|| deal.origin.raw_url.clone());

        let referral_stripped = match (&deal.origin.raw_url, &deal.origin.canonical_url) {
            (Some(raw), Some(canon)) => raw != canon,
            _ => false,
        };

        let has_alerts = !deal.matched_alerts.is_empty();
        let is_fav = deal.is_favorite;
        let is_expanded = self.expanded_reposts.contains(&deal.canonical_key);

        let fav_btn_id = SharedString::from(format!("fav-{}", deal.canonical_key));
        let copy_btn_id = SharedString::from(format!("copy-link-{}", deal.canonical_key));
        let open_btn_id = SharedString::from(format!("open-link-{}", deal.canonical_key));
        let tg_btn_id = SharedString::from(format!("tg-post-{}", deal.canonical_key));
        let card_id = SharedString::from(format!("deal-{}", deal.canonical_key));

        h_flex()
            .id(card_id)
            .test_support()
            .aria_label(SharedString::from(format!(
                "{} - {}",
                deal.origin_channel_title,
                deal.origin
                    .text
                    .lines()
                    .next()
                    .unwrap_or(&deal.canonical_key)
            )))
            .items_start()
            .gap_3()
            .w_full()
            .child(
                div()
                    .w(px(38.))
                    .h(px(38.))
                    .mt_1()
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(sender_color)
                    .text_color(gpui_kit::white())
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .font_weight(FontWeight::BOLD)
                    .child(initial),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .bg(cx.theme().group_box)
                    .border_1()
                    .border_color(if has_alerts {
                        cx.theme().warning
                    } else {
                        cx.theme().border
                    })
                    .rounded(px(12.))
                    .p_3p5()
                    .gap_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .flex_wrap()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(sender_color)
                                            .child(deal.origin_channel_title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!("@{}", deal.origin.channel_handle)),
                                    )
                                    .when_some(deal.origin.store_name.as_ref(), |this, store| {
                                        this.child(Tag::secondary().small().child(store.clone()))
                                    })
                                    .when(!deal.reposts.is_empty(), |this| {
                                        this.child(Tag::success().outline().small().child("1st to post"))
                                    }),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .mr_1()
                                            .child(time_str),
                                    )
                                    .child(
                                        Button::new(fav_btn_id)
                                            .xsmall()
                                            .ghost()
                                            .icon(
                                                Icon::new(if is_fav {
                                                    IconName::StarFill
                                                } else {
                                                    IconName::Star
                                                })
                                                .when(is_fav, |ic| {
                                                    ic.text_color(cx.theme().warning)
                                                }),
                                            )
                                            .tooltip(if is_fav {
                                                "Remove from Favorites"
                                            } else {
                                                "Save to Favorites"
                                            })
                                            .on_click(cx.listener({
                                                let key = key.clone();
                                                move |view, _, _, cx| {
                                                    view.toggle_favorite(&key, cx);
                                                }
                                            })),
                                    )
                                    .when_some(clean_url.as_ref(), |this, url| {
                                        let url_copy = url.clone();
                                        let url_open = url.clone();
                                        this.child(
                                            Button::new(copy_btn_id)
                                                .xsmall()
                                                .ghost()
                                                .icon(IconName::Copy)
                                                .tooltip("Copy clean referral-free URL")
                                                .on_click(cx.listener(
                                                    move |view, _, window, cx| {
                                                        view.copy_text_with_toast(
                                                            &url_copy,
                                                            "clean deal link",
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                )),
                                        )
                                        .child(
                                            Button::new(open_btn_id)
                                                .xsmall()
                                                .ghost()
                                                .icon(IconName::ExternalLink)
                                                .tooltip("Open clean link in browser")
                                                .on_click(move |_, _, cx| {
                                                    cx.open_url(&url_open);
                                                }),
                                        )
                                    }),
                            ),
                    )
                    .when(has_alerts, |this| {
                        this.child(
                            h_flex()
                                .gap_1p5()
                                .flex_wrap()
                                .items_center()
                                .child(
                                    Icon::new(IconName::Bell)
                                        .small()
                                        .text_color(cx.theme().warning),
                                )
                                .children(deal.matched_alerts.iter().map(|kw| {
                                    Tag::warning().small().child(format!("Alert: {kw}"))
                                })),
                        )
                    })
                    .when(
                        deal.origin.price_label.is_some() || !deal.origin.coupons.is_empty(),
                        |this| {
                            this.child(
                                h_flex()
                                    .gap_2()
                                    .flex_wrap()
                                    .items_center()
                                    .when_some(deal.origin.price_label.as_ref(), |row, price| {
                                        row.child(Tag::success().child(price.clone()))
                                    })
                                    .children(deal.origin.coupons.iter().enumerate().map(
                                        |(idx, coupon)| {
                                            let coupon_text = coupon.clone();
                                            let btn_id = SharedString::from(format!(
                                                "coupon-{}-{idx}",
                                                deal.canonical_key
                                            ));
                                            Button::new(btn_id)
                                                .xsmall()
                                                .outline()
                                                .icon(IconName::Copy)
                                                .label(format!("Coupon: {coupon}"))
                                                .tooltip("Copy coupon code")
                                                .on_click(cx.listener(
                                                    move |view, _, window, cx| {
                                                        view.copy_text_with_toast(
                                                            &coupon_text,
                                                            &format!("coupon {coupon_text}"),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                        },
                                    )),
                            )
                        },
                    )
                    .when(!deal.origin.text.trim().is_empty(), |this| {
                        this.child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().foreground)
                                .child(deal.origin.text.clone()),
                        )
                    })
                    .when_some(clean_url, |this, url| {
                        let url_open = url.clone();
                        let tg_url = deal.origin.permalink.clone();
                        this.child(
                            h_flex()
                                .justify_between()
                                .gap_2()
                                .px_2p5()
                                .py_1p5()
                                .rounded(px(8.))
                                .bg(cx.theme().secondary)
                                .border_1()
                                .border_color(cx.theme().border)
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .min_w_0()
                                        .flex_1()
                                        .child(
                                            Icon::new(IconName::Globe)
                                                .small()
                                                .text_color(cx.theme().muted_foreground),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .truncate()
                                                .text_color(cx.theme().link)
                                                .cursor_pointer()
                                                .id(SharedString::from(format!(
                                                    "url-link-{}",
                                                    deal.canonical_key
                                                )))
                                                .on_click(move |_, _, cx| {
                                                    cx.open_url(&url_open);
                                                })
                                                .child(short_display_url(&url)),
                                        )
                                        .when(referral_stripped, |row| {
                                            row.child(
                                                Tag::info()
                                                    .outline()
                                                    .small()
                                                    .child("Referral stripped"),
                                            )
                                        }),
                                )
                                .child(
                                    Button::new(tg_btn_id)
                                        .xsmall()
                                        .ghost()
                                        .label("Telegram post")
                                        .on_click(move |_, _, cx| {
                                            cx.open_url(&tg_url);
                                        }),
                                ),
                        )
                    })
                    .when(!deal.reposts.is_empty(), |this| {
                        let total_reposts = deal.reposts.len();
                        let visible_count = if is_expanded || total_reposts <= 3 {
                            total_reposts
                        } else {
                            3
                        };
                        let expand_key = deal.canonical_key.clone();

                        this.child(
                            h_flex()
                                .gap_1p5()
                                .flex_wrap()
                                .pt_1()
                                .border_t_1()
                                .border_color(cx.theme().border)
                                .items_center()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!(
                                            "Also reposted by {total_reposts} group{}:",
                                            if total_reposts == 1 { "" } else { "s" }
                                        )),
                                )
                                .children(deal.reposts.iter().take(visible_count).map(|rep| {
                                    let rep_color = channel_color(rep.color_index, dark);
                                    let rep_link = rep.permalink.clone();
                                    let delay = format_delay_short(rep.delay_secs);
                                    div()
                                        .id(SharedString::from(format!(
                                            "repost-{}-{}",
                                            deal.canonical_key, rep.channel_handle
                                        )))
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .border_1()
                                        .border_color(rep_color.alpha(0.45))
                                        .bg(rep_color.alpha(0.12))
                                        .text_xs()
                                        .text_color(rep_color)
                                        .cursor_pointer()
                                        .on_click(move |_, _, cx| {
                                            cx.open_url(&rep_link);
                                        })
                                        .child(format!("@{} ({delay})", rep.channel_handle))
                                }))
                                .when(total_reposts > 3, |row| {
                                    row.child(
                                        Button::new(SharedString::from(format!(
                                            "expand-reposts-{}",
                                            deal.canonical_key
                                        )))
                                        .xsmall()
                                        .ghost()
                                        .label(if is_expanded {
                                            "Show less".to_string()
                                        } else {
                                            format!("+{} more", total_reposts - 3)
                                        })
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            if !view.expanded_reposts.remove(&expand_key) {
                                                view.expanded_reposts.insert(expand_key.clone());
                                            }
                                            cx.notify();
                                        })),
                                    )
                                }),
                        )
                    }),
            )
    }

    fn render_feed_empty_state(&self, tab: NavTab, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, subtitle, show_onboarding) = match tab {
            NavTab::UnifiedFeed if self.channels.is_empty() => (
                "Welcome to Promogram",
                "Add public Telegram promotion groups (like t.me/promotom or t.me/nerdofertas) to unify deals into a single feed with referral codes stripped and first-poster attribution.",
                true,
            ),
            NavTab::UnifiedFeed if !self.search_query.trim().is_empty() => (
                "No matching deals",
                "Try clearing the search query or channel filter to see all unified deals.",
                false,
            ),
            NavTab::UnifiedFeed => (
                "No deals synced yet",
                "Click Refresh in the sidebar or check your enabled groups in Settings.",
                false,
            ),
            NavTab::Alerts if self.alerts.is_empty() => (
                "No keyword alerts configured",
                "Go to Settings -> Keyword Alerts to add terms like \"monitor\", \"rtx 4070\", or \"micro-ondas\".",
                false,
            ),
            NavTab::Alerts => (
                "No deals match your active alerts yet",
                "Matching deals from your groups will appear here automatically as they arrive.",
                false,
            ),
            NavTab::Favorites => (
                "No favorite deals saved yet",
                "Click the star icon on any deal in the Unified Feed or Alerts tab to save it here.",
                false,
            ),
            _ => ("Nothing here", "", false),
        };

        v_flex()
            .id("feed-empty")
            .test_support()
            .aria_label(SharedString::from(title))
            .w_full()
            .items_center()
            .justify_center()
            .py_12()
            .px_6()
            .gap_3()
            .bg(cx.theme().group_box)
            .border_1()
            .border_color(cx.theme().border)
            .rounded(px(12.))
            .child(
                Icon::new(match tab {
                    NavTab::Alerts => IconName::Bell,
                    NavTab::Favorites => IconName::Star,
                    _ => IconName::Inbox,
                })
                .large()
                .text_color(cx.theme().muted_foreground),
            )
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::BOLD)
                    .child(title),
            )
            .child(
                div()
                    .max_w(px(520.))
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(subtitle),
            )
            .when(show_onboarding, |this| {
                this.child(
                    h_flex()
                        .gap_2()
                        .pt_2()
                        .child(
                            Button::new("btn-add-samples")
                                .primary()
                                .icon(IconName::Plus)
                                .label("Add Promotom & Nerd Ofertas")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.add_sample_channels(cx);
                                })),
                        )
                        .child(
                            Button::new("btn-go-settings")
                                .outline()
                                .icon(IconName::Settings)
                                .label("Open Settings")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.active_tab = NavTab::Settings;
                                    cx.notify();
                                })),
                        ),
                )
            })
    }
}
