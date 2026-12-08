use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div,
    prelude::FluentBuilder as _, px, relative,
};

use crate::ui::{PromogramApp, channel_color, channel_initial, format_avg_lag};

impl PromogramApp {
    pub fn render_stats_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.theme().is_dark();
        let unique_deals = self.unified_deal_count();
        let dups_removed = self.feed_summary.duplicates_removed;
        let enabled_groups = self.channels.iter().filter(|c| c.enabled).count();
        let top_source = self
            .stats
            .iter()
            .filter(|s| s.enabled && s.original_deals > 0)
            .max_by(|a, b| {
                a.originality_pct
                    .partial_cmp(&b.originality_pct)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.original_deals.cmp(&b.original_deals))
            })
            .map(|s| format!("@{} ({:.0}%)", s.channel_handle, s.originality_pct))
            .unwrap_or_else(|| "—".to_string());

        let kpi_card = |id: &'static str, title: &'static str, value: String, subtitle: &'static str| {
            v_flex()
                .id(id)
                .test_support()
                .flex_1()
                .min_w(px(170.))
                .p_3p5()
                .gap_1()
                .rounded(px(10.))
                .bg(cx.theme().group_box)
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(title),
                )
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::BOLD)
                        .child(value),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(subtitle),
                )
        };

        v_flex()
            .id("stats-view")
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
                            .child("Group Originality & Repost Analytics"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("See which groups break new deals first vs. only reposting items already spotted elsewhere."),
                    ),
            )
            .child(
                v_flex()
                    .id("stats-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p_5()
                    .gap_4()
                    .child(
                        h_flex()
                            .gap_3()
                            .flex_wrap()
                            .child(kpi_card(
                                "kpi-unique-deals",
                                "Unique Deals",
                                unique_deals.to_string(),
                                "Deduplicated items in feed",
                            ))
                            .child(kpi_card(
                                "kpi-dups-removed",
                                "Duplicates Merged",
                                dups_removed.to_string(),
                                "Reposts hidden from feed",
                            ))
                            .child(kpi_card(
                                "kpi-tracked-groups",
                                "Active Groups",
                                enabled_groups.to_string(),
                                "Public Telegram channels",
                            ))
                            .child(kpi_card(
                                "kpi-top-source",
                                "Top Original Source",
                                top_source,
                                "Highest first-poster share",
                            )),
                    )
                    .when(self.stats.is_empty(), |this| {
                        this.child(
                            v_flex()
                                .p_8()
                                .items_center()
                                .gap_2()
                                .rounded(px(12.))
                                .bg(cx.theme().group_box)
                                .border_1()
                                .border_color(cx.theme().border)
                                .child(
                                    Icon::new(IconName::ChartPie)
                                        .large()
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Add public Telegram channels in Settings to track group originality."),
                                ),
                        )
                    })
                    .children(self.stats.iter().map(|stat| {
                        let color = channel_color(stat.color_index, dark);
                        let initial = channel_initial(&stat.channel_title, &stat.channel_handle);
                        let orig_ratio = if stat.total_messages == 0 {
                            0.0
                        } else {
                            (stat.original_deals as f32 / stat.total_messages as f32).clamp(0.0, 1.0)
                        };
                        let stat_label = format!(
                            "@{} - {} original, {} reposts, {:.0}% originality",
                            stat.channel_handle,
                            stat.original_deals,
                            stat.reposts,
                            stat.originality_pct
                        );

                        v_flex()
                            .id(SharedString::from(format!("stat-{}", stat.channel_handle)))
                            .test_support()
                            .aria_label(SharedString::from(stat_label))
                            .p_4()
                            .gap_3()
                            .rounded(px(12.))
                            .bg(cx.theme().group_box)
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(
                                h_flex()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        h_flex()
                                            .gap_3()
                                            .items_center()
                                            .child(
                                                div()
                                                    .w(px(34.))
                                                    .h(px(34.))
                                                    .rounded_full()
                                                    .bg(color)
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
                                                    .child(
                                                        h_flex()
                                                            .gap_2()
                                                            .items_center()
                                                            .child(
                                                                div()
                                                                    .text_sm()
                                                                    .font_weight(FontWeight::BOLD)
                                                                    .text_color(color)
                                                                    .child(stat.channel_title.clone()),
                                                            )
                                                            .when(!stat.enabled, |row| {
                                                                row.child(
                                                                    Tag::secondary()
                                                                        .small()
                                                                        .child("Paused"),
                                                                )
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(cx.theme().muted_foreground)
                                                            .child(format!("@{}", stat.channel_handle)),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_4()
                                            .flex_wrap()
                                            .child(metric_pill("Original (1st)", stat.original_deals.to_string(), cx.theme().success, cx))
                                            .child(metric_pill("Beat Others", stat.first_to_find.to_string(), cx.theme().primary, cx))
                                            .child(metric_pill("Reposts", stat.reposts.to_string(), cx.theme().warning, cx))
                                            .child(metric_pill("Originality", format!("{:.0}%", stat.originality_pct), color, cx))
                                            .child(metric_pill("Avg Lag", format_avg_lag(stat.avg_repost_delay_secs), cx.theme().muted_foreground, cx)),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .h(px(8.))
                                            .w_full()
                                            .rounded_full()
                                            .overflow_hidden()
                                            .bg(cx.theme().secondary)
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(orig_ratio))
                                                    .bg(color),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!("{} original deals", stat.original_deals))
                                            .child(format!("{} reposts of other groups", stat.reposts)),
                                    ),
                            )
                    })),
            )
    }
}

fn metric_pill(
    label: &'static str,
    value: String,
    accent: gpui_kit::Hsla,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    v_flex()
        .items_end()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::BOLD)
                .text_color(accent)
                .child(value),
        )
}
