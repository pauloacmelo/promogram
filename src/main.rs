use anyhow::Result;
use tracing_subscriber::EnvFilter;

use promogram::model::format_delay_short;
use promogram::store::Store;
use promogram::sync::{DEFAULT_TELEGRAM_BASE_URL, build_http_client, sync_channel_with_clients};
use promogram::telegram::parse_channel_handle;
use promogram::ui::run_desktop_app;

fn run_sync_preview(channels_arg: &str, alerts_arg: Option<&str>) -> Result<()> {
    let store = Store::open_in_memory()?;

    if let Some(alerts) = alerts_arg {
        for kw in alerts.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            store.add_alert_keyword(kw)?;
        }
    }

    let mut handles = Vec::new();
    for raw in channels_arg
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let handle = parse_channel_handle(raw)?;
        store.add_channel(&handle, None)?;
        handles.push(handle);
    }

    anyhow::ensure!(
        !handles.is_empty(),
        "Provide at least one public Telegram channel handle or URL."
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let http_client = build_http_client(true)?;
    let redirect_client = build_http_client(false)?;

    rt.block_on(async {
        for handle in &handles {
            let outcome = sync_channel_with_clients(
                &store,
                &http_client,
                &redirect_client,
                DEFAULT_TELEGRAM_BASE_URL,
                handle,
            )
            .await?;
            println!(
                "Synced @{} -> {} messages fetched",
                outcome.handle, outcome.new_messages
            );
        }
        Ok::<(), anyhow::Error>(())
    })?;

    let summary = store.load_unified_deals()?;
    println!(
        "\n=== UNIFIED FEED: {} unique deals ({} raw messages, {} duplicates removed) ===",
        summary.deals.len(),
        summary.total_raw_messages,
        summary.duplicates_removed
    );

    for (idx, deal) in summary.deals.iter().take(15).enumerate() {
        let title = deal
            .origin
            .text
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("(no text)");
        let clean_url = deal
            .origin
            .canonical_url
            .as_deref()
            .unwrap_or("(no product URL)");
        let store_label = deal.origin.store_name.as_deref().unwrap_or("Web");
        println!(
            "\n#{:02} [1st: @{} | {} | {}] {}",
            idx + 1,
            deal.origin.channel_handle,
            store_label,
            deal.origin.posted_at.format("%Y-%m-%d %H:%M UTC"),
            title
        );
        if let Some(ref price) = deal.origin.price_label {
            print!("     Price: {price}");
            if !deal.origin.coupons.is_empty() {
                print!(" | Coupons: {}", deal.origin.coupons.join(", "));
            }
            println!();
        }
        println!("     Clean URL: {clean_url}");
        if !deal.reposts.is_empty() {
            let rep_str: Vec<String> = deal
                .reposts
                .iter()
                .map(|r| format!("@{} ({})", r.channel_handle, format_delay_short(r.delay_secs)))
                .collect();
            println!("     Reposted by: {}", rep_str.join(", "));
        }
        if !deal.matched_alerts.is_empty() {
            println!("     Matched alerts: {}", deal.matched_alerts.join(", "));
        }
    }

    println!("\n=== GROUP ORIGINALITY STATS ===");
    for stat in store.compute_channel_stats()? {
        println!(
            "@{:<18} | Original (1st): {:>3} | Beat others: {:>3} | Reposts: {:>3} | Originality: {:>5.1}%",
            stat.channel_handle,
            stat.original_deals,
            stat.first_to_find,
            stat.reposts,
            stat.originality_pct
        );
    }

    Ok(())
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut preview_channels: Option<String> = None;
    let mut preview_alerts: Option<String> = None;

    let mut idx = 0usize;
    while idx < args.len() {
        match args[idx].as_str() {
            "--sync-preview" => {
                preview_channels = args.get(idx + 1).cloned();
                idx += 2;
            }
            arg if arg.starts_with("--sync-preview=") => {
                preview_channels = Some(arg.trim_start_matches("--sync-preview=").to_string());
                idx += 1;
            }
            "--alert" => {
                preview_alerts = args.get(idx + 1).cloned();
                idx += 2;
            }
            _ => {
                idx += 1;
            }
        }
    }

    if let Some(channels_arg) = preview_channels {
        return run_sync_preview(&channels_arg, preview_alerts.as_deref());
    }

    let store = Store::open_default()?;
    run_desktop_app(store);
    Ok(())
}
