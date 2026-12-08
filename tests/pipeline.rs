use std::collections::HashMap;
use std::sync::Arc;

use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use promogram::store::Store;
use promogram::sync::{build_http_client, sync_channel_with_clients};

#[derive(Clone)]
struct MockResponse {
    status: &'static str,
    headers: Vec<(String, String)>,
    body: String,
}

#[tokio::test]
async fn end_to_end_sync_dedup_redirects_first_poster_alerts_and_favorites() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock server");
    let port = listener.local_addr().unwrap().port();
    let base_url = format!("http://127.0.0.1:{port}");

    let mut routes: HashMap<String, MockResponse> = HashMap::new();

    // 1. Shortener -> 301 to Magalu product URL (direct canonical match stops immediately)
    routes.insert(
        "/short/magalu_a".to_string(),
        MockResponse {
            status: "301 Moved Permanently",
            headers: vec![(
                "Location".into(),
                "https://www.magazineluiza.com.br/suporte-monitor/p/hc8887d117/in/smor?partner_id=3440&promoter_id=895037".into(),
            )],
            body: String::new(),
        },
    );
    routes.insert(
        "/short/magalu_b".to_string(),
        MockResponse {
            status: "302 Found",
            headers: vec![(
                "Location".into(),
                "https://www.magazinevoce.com.br/magazinerunner/suporte/p/HC8887D117/?utm_source=tg".into(),
            )],
            body: String::new(),
        },
    );

    // 2. Shortener -> 302 to AWIN wrapping KaBuM product
    routes.insert(
        "/short/kabum_a".to_string(),
        MockResponse {
            status: "302 Found",
            headers: vec![(
                "Location".into(),
                "https://www.awin1.com/cread.php?awinmid=17729&awinaffid=1408527&ued=https%3A%2F%2Fwww.kabum.com.br%2Fproduto%2F908152%2Fjogo-borderlands-4-ps5".into(),
            )],
            body: String::new(),
        },
    );

    // 3. Shortener -> 301 to generic local store page that returns 403 WAF (must keep destination URL!)
    routes.insert(
        "/short/waf_store".to_string(),
        MockResponse {
            status: "301 Moved Permanently",
            headers: vec![(
                "Location".into(),
                format!("{base_url}/loja/micro-ondas-33l?utm_source=tg&fbclid=abc123&sku=33l"),
            )],
            body: String::new(),
        },
    );
    routes.insert(
        "/loja/micro-ondas-33l".to_string(),
        MockResponse {
            status: "403 Forbidden",
            headers: vec![("Content-Type".into(), "text/html".into())],
            body: "<html>Access Denied by WAF</html>".into(),
        },
    );

    // 4. Shortener -> 301 to /social/group_a returning Mercado Livre featured product HTML
    routes.insert(
        "/short/ml_social".to_string(),
        MockResponse {
            status: "301 Moved Permanently",
            headers: vec![(
                "Location".into(),
                format!("{base_url}/social/group_a?matt_tool=38634560"),
            )],
            body: String::new(),
        },
    );
    routes.insert(
        "/social/group_a".to_string(),
        MockResponse {
            status: "200 OK",
            headers: vec![("Content-Type".into(), "text/html".into())],
            body: r#"<html><body><a href="https://www.mercadolivre.com.br/perfume-stronger/p/MLB66715465?matt_tool=38634560#polycard_client=recommendations&amp;c_id=/home/card-featured/element&amp;c_uid=1">Featured</a></body></html>"#.into(),
        },
    );

    // Channel group_a (earlier poster on Magalu & Amazon, later poster on KaBuM)
    routes.insert(
        "/s/group_a".to_string(),
        MockResponse {
            status: "200 OK",
            headers: vec![("Content-Type".into(), "text/html; charset=utf-8".into())],
            body: format!(
                r#"<!DOCTYPE html><html><body>
<div class="tgme_channel_info_header_title"><span>Group Alpha</span></div>
<div class="tgme_channel_history">
  <div class="tgme_widget_message" data-post="group_a/101">
    <div class="tgme_widget_message_text">Suporte Articulado 2 Monitores<br/>R$ 106<br/>Cupom: <code>FERIAS20</code><br/><a href="{base_url}/short/magalu_a">{base_url}/short/magalu_a</a></div>
    <a class="tgme_widget_message_date" href="https://t.me/group_a/101"><time datetime="2026-12-07T10:00:00+00:00">10:00</time></a>
  </div>
  <div class="tgme_widget_message" data-post="group_a/102">
    <div class="tgme_widget_message_text">Borderlands 4 PS5<br/>R$ 102<br/><a href="{base_url}/short/kabum_a">{base_url}/short/kabum_a</a></div>
    <a class="tgme_widget_message_date" href="https://t.me/group_a/102"><time datetime="2026-12-07T10:20:00+00:00">10:20</time></a>
  </div>
  <div class="tgme_widget_message" data-post="group_a/103">
    <div class="tgme_widget_message_text">Micro-ondas 33L Philco<br/>R$ 309<br/><a href="{base_url}/short/waf_store">{base_url}/short/waf_store</a></div>
    <a class="tgme_widget_message_date" href="https://t.me/group_a/103"><time datetime="2026-12-07T10:25:00+00:00">10:25</time></a>
  </div>
  <div class="tgme_widget_message" data-post="group_a/104">
    <div class="tgme_widget_message_text">Perfume Stronger With You<br/>R$ 232<br/><a href="{base_url}/short/ml_social">{base_url}/short/ml_social</a></div>
    <a class="tgme_widget_message_date" href="https://t.me/group_a/104"><time datetime="2026-12-07T10:30:00+00:00">10:30</time></a>
  </div>
</div></body></html>"#
            ),
        },
    );

    // Channel group_b (reposted Magalu 5m later, posted KaBuM 10m EARLIER than group_a, plus direct Amazon)
    // Also includes self-promo link https://group_b.com/t that must be ignored!
    routes.insert(
        "/s/group_b".to_string(),
        MockResponse {
            status: "200 OK",
            headers: vec![("Content-Type".into(), "text/html; charset=utf-8".into())],
            body: format!(
                r#"<!DOCTYPE html><html><body>
<div class="tgme_channel_info_header_title"><span>Group Beta</span></div>
<div class="tgme_channel_history">
  <div class="tgme_widget_message" data-post="group_b/501">
    <div class="tgme_widget_message_text">Suporte 2 Monitores<br/>R$ 106<br/><a href="{base_url}/short/magalu_b">{base_url}/short/magalu_b</a><br/>Mais grupos: <a href="https://group_b.com/t">https://group_b.com/t</a></div>
    <a class="tgme_widget_message_date" href="https://t.me/group_b/501"><time datetime="2026-12-07T10:05:00+00:00">10:05</time></a>
  </div>
  <div class="tgme_widget_message" data-post="group_b/502">
    <div class="tgme_widget_message_text">Jogo Borderlands 4 PS5<br/>R$ 102<br/><a href="https://www.kabum.com.br/produto/908152/borderlands?aw_affid=999">https://www.kabum.com.br/produto/908152/borderlands?aw_affid=999</a></div>
    <a class="tgme_widget_message_date" href="https://t.me/group_b/502"><time datetime="2026-12-07T10:10:00+00:00">10:10</time></a>
  </div>
  <div class="tgme_widget_message" data-post="group_b/503">
    <div class="tgme_widget_message_text">Osciloscópio Digital Hantek<br/>R$ 478<br/><a href="https://www.amazon.com.br/dp/B0F8PB2JXY?tag=groupb-20&smid=123">https://www.amazon.com.br/dp/B0F8PB2JXY?tag=groupb-20&smid=123</a></div>
    <a class="tgme_widget_message_date" href="https://t.me/group_b/503"><time datetime="2026-12-07T10:35:00+00:00">10:35</time></a>
  </div>
</div></body></html>"#
            ),
        },
    );

    let routes = Arc::new(routes);
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let routes = Arc::clone(&routes);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let target = first_line.split_whitespace().nth(1).unwrap_or("/");
                let path = target.split('?').next().unwrap_or(target);

                let resp = routes.get(path).cloned().unwrap_or_else(|| MockResponse {
                    status: "404 Not Found",
                    headers: vec![("Content-Type".into(), "text/plain".into())],
                    body: format!("not found: {path}"),
                });

                let mut raw = format!(
                    "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                    resp.status,
                    resp.body.len()
                );
                for (k, v) in &resp.headers {
                    raw.push_str(&format!("{k}: {v}\r\n"));
                }
                raw.push_str("\r\n");
                raw.push_str(&resp.body);
                let _ = stream.write_all(raw.as_bytes()).await;
            });
        }
    });

    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("promogram_test.db");

    {
        let store = Store::open(&db_path).unwrap();
        store.add_channel("group_a", None).unwrap();
        store.add_channel("group_b", None).unwrap();
        store.add_alert_keyword("osciloscopio").unwrap();
        store.add_alert_keyword("microondas").unwrap();

        let http_client = build_http_client(true).unwrap();
        let redirect_client = build_http_client(false).unwrap();

        let out_a =
            sync_channel_with_clients(&store, &http_client, &redirect_client, &base_url, "group_a")
                .await
                .unwrap();
        assert_eq!(out_a.new_messages, 4);
        assert_eq!(out_a.new_alert_deals.len(), 1); // micro-ondas matched microondas!

        let out_b =
            sync_channel_with_clients(&store, &http_client, &redirect_client, &base_url, "group_b")
                .await
                .unwrap();
        assert_eq!(out_b.new_messages, 3);
        assert_eq!(out_b.new_alert_deals.len(), 1); // Osciloscópio matched osciloscopio!

        // Total raw = 7; Magalu (group_a + group_b) & KaBuM (group_b + group_a) merged => 5 unique deals, 2 duplicates removed!
        let feed = store.load_unified_deals().unwrap();
        assert_eq!(feed.total_raw_messages, 7);
        assert_eq!(feed.deals.len(), 5);
        assert_eq!(feed.duplicates_removed, 2);

        // Verify Magalu deal credited to group_a (10:00) with group_b (+5m = 300s) repost
        let magalu = feed
            .deals
            .iter()
            .find(|d| d.canonical_key == "magalu:hc8887d117")
            .unwrap();
        assert_eq!(magalu.origin.channel_handle, "group_a");
        assert_eq!(magalu.origin.coupons, vec!["FERIAS20"]);
        assert_eq!(
            magalu.origin.canonical_url.as_deref(),
            Some("https://www.magazineluiza.com.br/p/hc8887d117")
        );
        assert_eq!(magalu.reposts.len(), 1);
        assert_eq!(magalu.reposts[0].channel_handle, "group_b");
        assert_eq!(magalu.reposts[0].delay_secs, 300);

        // Verify KaBuM deal re-attributed to group_b (10:10) even though group_a (10:20) was synced first!
        let kabum = feed
            .deals
            .iter()
            .find(|d| d.canonical_key == "kabum:908152")
            .unwrap();
        assert_eq!(kabum.origin.channel_handle, "group_b");
        assert_eq!(
            kabum.origin.canonical_url.as_deref(),
            Some("https://www.kabum.com.br/produto/908152")
        );
        assert_eq!(kabum.reposts.len(), 1);
        assert_eq!(kabum.reposts[0].channel_handle, "group_a");
        assert_eq!(kabum.reposts[0].delay_secs, 600);

        // Verify WAF 403 preserved destination URL & stripped utm_source/fbclid
        let waf_deal = feed
            .deals
            .iter()
            .find(|d| d.origin.channel_id_or_text_contains("Micro-ondas"))
            .unwrap();
        assert_eq!(
            waf_deal.origin.canonical_url.as_deref(),
            Some(format!("{base_url}/loja/micro-ondas-33l?sku=33l").as_str())
        );
        assert_eq!(waf_deal.matched_alerts, vec!["microondas"]);

        // Verify ML /social/ extraction found MLB66715465
        let ml_deal = feed
            .deals
            .iter()
            .find(|d| d.canonical_key == "ml:mercadolivre.com.br:MLB66715465")
            .unwrap();
        assert_eq!(
            ml_deal.origin.canonical_url.as_deref(),
            Some("https://www.mercadolivre.com.br/p/MLB66715465")
        );

        // Favorite a deal and check stats
        assert!(store.toggle_favorite("kabum:908152").unwrap());
        let stats = store.compute_channel_stats().unwrap();
        let stat_a = stats.iter().find(|s| s.channel_handle == "group_a").unwrap();
        let stat_b = stats.iter().find(|s| s.channel_handle == "group_b").unwrap();
        assert_eq!(stat_a.original_deals, 3);
        assert_eq!(stat_a.reposts, 1);
        assert_eq!(stat_b.original_deals, 2);
        assert_eq!(stat_b.reposts, 1);
    }

    // Reopen SQLite file from disk to verify persistence across restarts
    let reopened = Store::open(&db_path).unwrap();
    let feed = reopened.load_unified_deals().unwrap();
    assert_eq!(feed.deals.len(), 5);
    assert!(
        feed.deals
            .iter()
            .find(|d| d.canonical_key == "kabum:908152")
            .unwrap()
            .is_favorite
    );
}

trait DealTextExt {
    fn channel_id_or_text_contains(&self, needle: &str) -> bool;
}

impl DealTextExt for promogram::model::RawMessage {
    fn channel_id_or_text_contains(&self, needle: &str) -> bool {
        self.text.contains(needle)
    }
}
