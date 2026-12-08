use chrono::{Duration, Utc};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Bounds, Size, TestAppContext, WindowBounds, WindowOptions, px, size,
};
use tempfile::TempDir;

use promogram::model::RawMessage;
use promogram::store::Store;
use promogram::ui::PromogramApp;

fn seed_store(store: &Store) {
    store
        .add_channel("promotom", Some("Promotom"))
        .expect("add promotom");
    store
        .add_channel("nerdofertas", Some("Nerd Ofertas"))
        .expect("add nerdofertas");

    let t0 = Utc::now() - Duration::minutes(30);
    let t_repost = t0 + Duration::minutes(4);
    let t_other = t0 + Duration::minutes(10);

    store
        .upsert_raw_messages(&[
            RawMessage {
                channel_handle: "promotom".to_string(),
                message_id: 1001,
                posted_at: t0,
                permalink: "https://t.me/promotom/1001".to_string(),
                text: "Osciloscópio Digital Hantek DSO2C10 100MHz".to_string(),
                coupons: vec!["PROMO10".to_string()],
                price_label: Some("R$ 478".to_string()),
                photo_url: None,
                raw_url: Some(
                    "https://www.amazon.com.br/dp/B0F8PB2JXY?tag=promotom05-20".to_string(),
                ),
                resolved_url: Some(
                    "https://www.amazon.com.br/dp/B0F8PB2JXY?tag=promotom05-20".to_string(),
                ),
                canonical_url: Some("https://www.amazon.com.br/dp/B0F8PB2JXY".to_string()),
                canonical_key: "amazon:amazon.com.br:B0F8PB2JXY".to_string(),
                store_name: Some("Amazon".to_string()),
                views: Some("1.6K".to_string()),
            },
            RawMessage {
                channel_handle: "nerdofertas".to_string(),
                message_id: 2001,
                posted_at: t_repost,
                permalink: "https://t.me/nerdofertas/2001".to_string(),
                text: "Osciloscópio Hantek 2 Canais".to_string(),
                coupons: vec![],
                price_label: Some("R$ 478".to_string()),
                photo_url: None,
                raw_url: Some(
                    "https://www.amazon.com.br/dp/B0F8PB2JXY?tag=nerdofertas-20".to_string(),
                ),
                resolved_url: Some(
                    "https://www.amazon.com.br/dp/B0F8PB2JXY?tag=nerdofertas-20".to_string(),
                ),
                canonical_url: Some("https://www.amazon.com.br/dp/B0F8PB2JXY".to_string()),
                canonical_key: "amazon:amazon.com.br:B0F8PB2JXY".to_string(),
                store_name: Some("Amazon".to_string()),
                views: Some("2.1K".to_string()),
            },
            RawMessage {
                channel_handle: "nerdofertas".to_string(),
                message_id: 2002,
                posted_at: t_other,
                permalink: "https://t.me/nerdofertas/2002".to_string(),
                text: "Borderlands 4 PS5".to_string(),
                coupons: vec!["GARANTEJA".to_string()],
                price_label: Some("R$ 102".to_string()),
                photo_url: None,
                raw_url: Some("https://www.kabum.com.br/produto/908152?aw_affid=999".to_string()),
                resolved_url: Some(
                    "https://www.kabum.com.br/produto/908152?aw_affid=999".to_string(),
                ),
                canonical_url: Some("https://www.kabum.com.br/produto/908152".to_string()),
                canonical_key: "kabum:908152".to_string(),
                store_name: Some("KaBuM!".to_string()),
                views: Some("2.9K".to_string()),
            },
        ])
        .expect("seed raw messages");
}

fn window_opts(size_px: Size<gpui_kit::Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size_px,
        ))),
        ..Default::default()
    }
}

#[gpui_kit::test]
async fn ui_settings_alerts_favorites_and_stats_workflow(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);

    let tmp = TempDir::new().unwrap();
    let store = Store::open(tmp.path().join("ui_test.db")).unwrap();
    seed_store(&store);

    let store_for_view = store.clone();
    let (handle, _app) = cx
        .update(|cx| {
            gpui_kit::open_window(window_opts(size(px(1200.), px(800.))), cx, move |window, cx| {
                cx.new(|cx| PromogramApp::new_with_store(store_for_view, None, window, cx))
            })
        })
        .await
        .expect("open Promogram window");

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);

        // 1. Unified Feed shows 2 deduplicated deals (1 repost merged)
        let summary = window.find("feed-summary");
        assert_eq!(
            summary.label(),
            Some("2 unique deals · 1 repost merged")
        );
        assert!(window.try_find("deal-amazon:amazon.com.br:B0F8PB2JXY").is_some());
        assert!(window.try_find("deal-kabum:908152").is_some());

        // 2. Favorite the Amazon deal, verify Favorites tab, then unfavorite it
        window.click("fav-amazon:amazon.com.br:B0F8PB2JXY", cx);
        window.click("nav-favorites", cx);
        assert!(window.try_find("deal-amazon:amazon.com.br:B0F8PB2JXY").is_some());
        assert!(window.try_find("deal-kabum:908152").is_none());

        window.click("fav-amazon:amazon.com.br:B0F8PB2JXY", cx);
        assert!(window.try_find("feed-empty").is_some());

        // 3. Open Settings, test private invite rejection and valid channel addition
        window.click("nav-settings", cx);
        window.click("channel-url-input", cx);
        window.input("https://t.me/+secretInvite", cx);
        window.click("btn-add-channel", cx);

        let err = window.find("channel-error");
        assert!(err.visible());
        assert!(
            err.label()
                .unwrap_or_default()
                .contains("Private invite links")
        );
        assert!(store.get_channel("+secretInvite").unwrap().is_none());

        // Clear input reliably with select-all + backspace and add a valid public channel
        window.click("channel-url-input", cx);
        window.press(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" }, cx);
        window.press("backspace", cx);
        assert_eq!(window.find("channel-url-input").value(), Some(""));
        window.input("t.me/ofertasdev", cx);
        window.click("btn-add-channel", cx);
        assert!(window.try_find("channel-error").is_none());
        assert!(window.try_find("channel-row-ofertasdev").is_some());
        assert!(store.get_channel("ofertasdev").unwrap().is_some());

        // 4. Add an accent-insensitive keyword alert ("osciloscopio") and verify Alerts tab
        window.click("alert-keyword-input", cx);
        window.input("osciloscopio", cx);
        window.click("btn-add-alert", cx);

        window.click("nav-alerts", cx);
        assert!(window.try_find("deal-amazon:amazon.com.br:B0F8PB2JXY").is_some());
        assert!(window.try_find("deal-kabum:908152").is_none());

        // 5. Verify Group Stats view shows first-poster metrics
        window.click("nav-stats", cx);
        let stat_promo = window.find("stat-promotom");
        assert!(
            stat_promo
                .label()
                .unwrap_or_default()
                .contains("1 original, 0 reposts, 100% originality")
        );
        let stat_nerd = window.find("stat-nerdofertas");
        assert!(
            stat_nerd
                .label()
                .unwrap_or_default()
                .contains("1 original, 1 reposts, 50% originality")
        );
    })
    .expect("run UI workflow assertions");
}
