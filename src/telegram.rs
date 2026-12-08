use std::collections::HashSet;
use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use regex::Regex;
use reqwest::header::{ACCEPT, USER_AGENT};
use scraper::{ElementRef, Html, Node, Selector};
use thiserror::Error;
use url::Url;

use crate::alerts::{extract_coupons, extract_price};
use crate::url_canon::extract_product_urls;

static HANDLE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9_]{3,31}$").expect("valid handle regex"));

static URL_IN_TEXT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"https?://[^\s<>"')\]}]+"#).expect("valid url regex"));

static BG_IMAGE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"background-image\s*:\s*url\(\s*['"]?([^'")]+)['"]?\s*\)"#)
        .expect("valid bg image regex")
});

static BEFORE_QUERY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"before=(\d+)").expect("valid before query regex"));

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ChannelParseError {
    #[error("Please enter a public Telegram channel URL or @handle (e.g. t.me/promotom).")]
    Empty,
    #[error(
        "Private invite links (t.me/+... or joinchat) are not supported. Only public Telegram channels with a @username work."
    )]
    PrivateInviteLink,
    #[error(
        "Invalid Telegram channel '{0}'. Expected a public URL like https://t.me/promotom or @promotom."
    )]
    InvalidFormat(String),
}

#[derive(Debug, Error)]
pub enum TelegramError {
    #[error("HTTP error fetching channel '{handle}': {source}")]
    Http {
        handle: String,
        #[source]
        source: reqwest::Error,
    },
    #[error("Telegram returned HTTP {status} for channel '{handle}'")]
    HttpStatus { handle: String, status: u16 },
    #[error(
        "Channel '@{0}' has no public web preview (it may not exist, be private, or have web preview disabled)."
    )]
    ChannelUnavailable(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTelegramMessage {
    pub channel_handle: String,
    pub message_id: i64,
    pub posted_at: DateTime<Utc>,
    pub permalink: String,
    pub text: String,
    pub coupons: Vec<String>,
    pub price_label: Option<String>,
    pub photo_url: Option<String>,
    pub candidate_urls: Vec<String>,
    pub views: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedChannelPage {
    pub handle: String,
    pub title: String,
    pub avatar_url: Option<String>,
    pub messages: Vec<ParsedTelegramMessage>,
    pub next_before: Option<i64>,
}

/// Normalize user input (`t.me/promotom`, `https://t.me/s/promotom`, `@promotom`, `promotom`)
/// into a validated lowercase Telegram public handle.
pub fn parse_channel_handle(input: &str) -> Result<String, ChannelParseError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ChannelParseError::Empty);
    }

    if trimmed.starts_with('+') {
        return Err(ChannelParseError::PrivateInviteLink);
    }

    let candidate_str = if trimmed.contains("://") {
        trimmed.to_string()
    } else if trimmed.starts_with("t.me/")
        || trimmed.starts_with("telegram.me/")
        || trimmed.starts_with("telegram.dog/")
        || trimmed.starts_with("www.t.me/")
    {
        format!("https://{trimmed}")
    } else {
        let bare = trimmed.trim_start_matches('@').trim_matches('/');
        if bare.starts_with('+') || bare.to_ascii_lowercase().starts_with("joinchat/") {
            return Err(ChannelParseError::PrivateInviteLink);
        }
        if !HANDLE_RE.is_match(bare) {
            return Err(ChannelParseError::InvalidFormat(trimmed.to_string()));
        }
        return Ok(bare.to_ascii_lowercase());
    };

    let url = Url::parse(&candidate_str)
        .map_err(|_| ChannelParseError::InvalidFormat(trimmed.to_string()))?;

    let host = url
        .host_str()
        .map(|h| h.to_ascii_lowercase())
        .unwrap_or_default();
    let host_bare = host.strip_prefix("www.").unwrap_or(&host);
    if !matches!(host_bare, "t.me" | "telegram.me" | "telegram.dog") {
        return Err(ChannelParseError::InvalidFormat(trimmed.to_string()));
    }

    let segments: Vec<&str> = url
        .path_segments()
        .map(|s| s.filter(|seg| !seg.is_empty()).collect())
        .unwrap_or_default();

    if segments.is_empty() {
        return Err(ChannelParseError::InvalidFormat(trimmed.to_string()));
    }

    let first = segments[0];
    if first.starts_with('+') || first.eq_ignore_ascii_case("joinchat") {
        return Err(ChannelParseError::PrivateInviteLink);
    }

    let raw_handle = if first == "s" {
        segments
            .get(1)
            .copied()
            .ok_or_else(|| ChannelParseError::InvalidFormat(trimmed.to_string()))?
    } else {
        first
    };

    let clean = raw_handle.trim_start_matches('@');
    if !HANDLE_RE.is_match(clean) {
        return Err(ChannelParseError::InvalidFormat(trimmed.to_string()));
    }

    Ok(clean.to_ascii_lowercase())
}

fn collect_text_and_tokens(
    element: ElementRef<'_>,
    out_text: &mut String,
    code_tokens: &mut Vec<String>,
    hrefs: &mut Vec<String>,
) {
    let el = element.value();
    let tag = el.name();
    if tag == "br" {
        out_text.push('\n');
        return;
    }
    if tag == "a"
        && let Some(href) = el.attr("href")
    {
        hrefs.push(href.trim().to_string());
    }
    if tag == "code" {
        let code_buf: String = element.text().collect();
        let trimmed = code_buf.trim();
        if !trimmed.is_empty() {
            code_tokens.push(trimmed.to_string());
        }
        out_text.push_str(&code_buf);
        return;
    }
    for child in element.children() {
        match child.value() {
            Node::Text(t) => out_text.push_str(t.as_ref()),
            Node::Element(_) => {
                if let Some(child_el) = ElementRef::wrap(child) {
                    collect_text_and_tokens(child_el, out_text, code_tokens, hrefs);
                }
            }
            _ => {}
        }
    }
}

fn clean_message_text(raw: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut blank_run = 0usize;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !lines.is_empty() {
                lines.push(String::new());
            }
        } else {
            blank_run = 0;
            lines.push(trimmed.to_string());
        }
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines.join("\n")
}

fn normalize_url_candidate(raw: &str) -> String {
    raw.trim()
        .trim_end_matches(['.', ',', ';', ')', ']', '!'])
        .to_string()
}

fn parse_single_message(
    msg_el: ElementRef<'_>,
    fallback_handle: &str,
) -> Option<ParsedTelegramMessage> {
    let data_post = msg_el.value().attr("data-post")?;
    let mut parts = data_post.split('/');
    let post_handle = parts.next()?.trim().to_ascii_lowercase();
    let message_id: i64 = parts.next()?.trim().parse().ok()?;
    let channel_handle = if post_handle.is_empty() {
        fallback_handle.to_ascii_lowercase()
    } else {
        post_handle
    };

    let date_sel = Selector::parse("a.tgme_widget_message_date").ok()?;
    let time_sel = Selector::parse("time[datetime]").ok()?;
    let text_sel = Selector::parse(".tgme_widget_message_text").ok()?;
    let views_sel = Selector::parse(".tgme_widget_message_views").ok()?;
    let photo_sel = Selector::parse(".tgme_widget_message_photo_wrap").ok()?;
    let preview_sel = Selector::parse("a.tgme_widget_message_link_preview").ok()?;

    let date_el = msg_el.select(&date_sel).next()?;
    let permalink = date_el
        .value()
        .attr("href")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| format!("https://t.me/{channel_handle}/{message_id}"));

    let datetime_str = date_el
        .select(&time_sel)
        .next()
        .and_then(|t| t.value().attr("datetime"))?;
    let posted_at = DateTime::parse_from_rfc3339(datetime_str.trim())
        .ok()?
        .with_timezone(&Utc);

    let views = msg_el
        .select(&views_sel)
        .next()
        .map(|v| v.text().collect::<String>().trim().to_string())
        .filter(|s| !s.is_empty());

    let photo_url = msg_el
        .select(&photo_sel)
        .next()
        .and_then(|p| p.value().attr("style"))
        .and_then(|style| BG_IMAGE_RE.captures(style))
        .map(|caps| caps[1].trim().to_string());

    let mut raw_text = String::new();
    let mut code_tokens = Vec::new();
    let mut extracted_links = Vec::new();

    if let Some(text_el) = msg_el.select(&text_sel).next() {
        collect_text_and_tokens(text_el, &mut raw_text, &mut code_tokens, &mut extracted_links);
    }

    let text = clean_message_text(&raw_text);

    // Also scan plain text for URLs in case Telegram didn't wrap one in <a>
    for m in URL_IN_TEXT_RE.find_iter(&text) {
        extracted_links.push(normalize_url_candidate(m.as_str()));
    }
    // Fallback: link preview anchor
    for prev in msg_el.select(&preview_sel) {
        if let Some(href) = prev.value().attr("href") {
            extracted_links.push(href.trim().to_string());
        }
    }

    let candidate_urls = extract_product_urls(&extracted_links, &channel_handle);

    // Skip completely empty non-deal service messages
    if text.is_empty() && candidate_urls.is_empty() && photo_url.is_none() {
        return None;
    }

    let price_label = extract_price(&text);
    let coupons = extract_coupons(&text, &code_tokens);

    Some(ParsedTelegramMessage {
        channel_handle,
        message_id,
        posted_at,
        permalink,
        text,
        coupons,
        price_label,
        photo_url,
        candidate_urls,
        views,
    })
}

/// Parse a `https://t.me/s/<handle>` HTML page into channel metadata + messages.
pub fn parse_channel_html(handle: &str, html: &str) -> Result<ParsedChannelPage, TelegramError> {
    let clean_handle = handle.trim_start_matches('@').to_ascii_lowercase();
    let doc = Html::parse_document(html);

    let history_sel = Selector::parse(".tgme_channel_history").expect("valid selector");
    let msg_sel = Selector::parse(".tgme_widget_message[data-post]").expect("valid selector");
    let title_sel = Selector::parse(".tgme_channel_info_header_title").expect("valid selector");
    let avatar_sel = Selector::parse(".tgme_page_photo_image img").expect("valid selector");
    let more_sel = Selector::parse(".tme_messages_more, a[href*=\"?before=\"]").expect("valid selector");

    let has_history = doc.select(&history_sel).next().is_some();
    let msg_nodes: Vec<ElementRef<'_>> = doc.select(&msg_sel).collect();

    if !has_history && msg_nodes.is_empty() {
        return Err(TelegramError::ChannelUnavailable(clean_handle));
    }

    let title = doc
        .select(&title_sel)
        .next()
        .map(|el| {
            el.text()
                .collect::<Vec<_>>()
                .join(" ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| clean_handle.clone());

    let avatar_url = doc
        .select(&avatar_sel)
        .next()
        .and_then(|img| img.value().attr("src"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut messages = Vec::with_capacity(msg_nodes.len());
    for msg_el in msg_nodes {
        if let Some(parsed) = parse_single_message(msg_el, &clean_handle) {
            messages.push(parsed);
        }
    }

    let mut next_before: Option<i64> = None;
    for el in doc.select(&more_sel) {
        if let Some(val) = el.value().attr("data-before").and_then(|s| s.parse::<i64>().ok()) {
            next_before = Some(val);
            break;
        }
        if let Some(href) = el.value().attr("href")
            && let Some(caps) = BEFORE_QUERY_RE.captures(href)
            && let Ok(val) = caps[1].parse::<i64>()
        {
            next_before = Some(val);
            break;
        }
    }

    Ok(ParsedChannelPage {
        handle: clean_handle,
        title,
        avatar_url,
        messages,
        next_before,
    })
}

/// Fetch one or more pages of a public Telegram channel preview (`{base_url}/s/{handle}`).
pub async fn fetch_channel_messages(
    client: &reqwest::Client,
    base_url: &str,
    handle: &str,
    pages: usize,
) -> Result<ParsedChannelPage, TelegramError> {
    let clean_handle = handle.trim_start_matches('@').to_ascii_lowercase();
    let base = base_url.trim_end_matches('/');
    let page_limit = pages.max(1);

    let mut all_messages = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut title = clean_handle.clone();
    let mut avatar_url = None;
    let mut cursor: Option<i64> = None;

    for page_idx in 0..page_limit {
        let url = match cursor {
            Some(before) => format!("{base}/s/{clean_handle}?before={before}"),
            None => format!("{base}/s/{clean_handle}"),
        };

        let resp = client
            .get(&url)
            .header(
                USER_AGENT,
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            )
            .header(ACCEPT, "text/html,application/xhtml+xml")
            .timeout(std::time::Duration::from_secs(12))
            .send()
            .await
            .map_err(|source| TelegramError::Http {
                handle: clean_handle.clone(),
                source,
            })?;

        let status = resp.status().as_u16();
        if !resp.status().is_success() {
            return Err(TelegramError::HttpStatus {
                handle: clean_handle,
                status,
            });
        }

        let html = resp.text().await.map_err(|source| TelegramError::Http {
            handle: clean_handle.clone(),
            source,
        })?;

        let parsed = parse_channel_html(&clean_handle, &html)?;
        if page_idx == 0 {
            title = parsed.title;
            avatar_url = parsed.avatar_url;
        }

        for msg in parsed.messages {
            if seen_ids.insert(msg.message_id) {
                all_messages.push(msg);
            }
        }

        match parsed.next_before {
            Some(next) if Some(next) != cursor => cursor = Some(next),
            _ => break,
        }
    }

    all_messages.sort_by_key(|m| m.message_id);

    Ok(ParsedChannelPage {
        handle: clean_handle,
        title,
        avatar_url,
        messages: all_messages,
        next_before: cursor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_public_channel_urls_and_rejects_private_invites() {
        assert_eq!(parse_channel_handle("t.me/promotom").unwrap(), "promotom");
        assert_eq!(
            parse_channel_handle("https://t.me/s/NerdOfertas/").unwrap(),
            "nerdofertas"
        );
        assert_eq!(
            parse_channel_handle("http://telegram.me/promotom?start=1").unwrap(),
            "promotom"
        );
        assert_eq!(parse_channel_handle("@Promotom").unwrap(), "promotom");
        assert_eq!(parse_channel_handle("nerdofertas").unwrap(), "nerdofertas");

        assert_eq!(
            parse_channel_handle("https://t.me/+AbCdEf123456"),
            Err(ChannelParseError::PrivateInviteLink)
        );
        assert_eq!(
            parse_channel_handle("https://t.me/joinchat/AAAAAE123"),
            Err(ChannelParseError::PrivateInviteLink)
        );
        assert!(matches!(
            parse_channel_handle("https://example.com/promotom"),
            Err(ChannelParseError::InvalidFormat(_))
        ));
    }

    #[test]
    fn parses_realistic_telegram_channel_html() {
        let html = r#"<!DOCTYPE html>
<html>
<body>
<div class="tgme_channel_info">
  <div class="tgme_page_photo_image"><img src="https://cdn1.telesco.pe/avatar.jpg"></div>
  <div class="tgme_channel_info_header_title"><span dir="auto">NERD OFERTAS <i class="emoji"><b>🤓</b></i></span></div>
</div>
<div class="tgme_channel_history js-message_history">
  <a class="tme_messages_more" href="/s/nerdofertas?before=158890" data-before="158890">Load more</a>
  <div class="tgme_widget_message_wrap">
    <div class="tgme_widget_message" data-post="nerdofertas/158891">
      <a class="tgme_widget_message_photo_wrap" href="https://t.me/nerdofertas/158891" style="width:800px;background-image:url('https://cdn1.telesco.pe/deal.jpg')"></a>
      <div class="tgme_widget_message_text js-message_text" dir="auto">
        <i class="emoji"><b>➡️</b></i> Jogo Borderlands 4, PS5<br/><br/>
        <i class="emoji"><b>✅</b></i> R&#036; 102<br/>
        <i class="emoji"><b>🏷</b></i> Cupom: <code>GARANTEJA</code><br/><br/>
        <a href="https://ofertou.ai/D3kU-Kabum" target="_blank">https://ofertou.ai/D3kU-Kabum</a><br/><br/>
        Mais grupos: <a href="https://nerdofertas.com/t">https://nerdofertas.com/t</a>
      </div>
      <div class="tgme_widget_message_footer">
        <span class="tgme_widget_message_views">2.91K</span>
        <a class="tgme_widget_message_date" href="https://t.me/nerdofertas/158891">
          <time datetime="2026-12-07T19:47:11+00:00" class="time">19:47</time>
        </a>
      </div>
    </div>
  </div>
</div>
</body>
</html>"#;

        let page = parse_channel_html("nerdofertas", html).expect("parses channel html");
        assert_eq!(page.handle, "nerdofertas");
        assert_eq!(page.title, "NERD OFERTAS 🤓");
        assert_eq!(
            page.avatar_url.as_deref(),
            Some("https://cdn1.telesco.pe/avatar.jpg")
        );
        assert_eq!(page.next_before, Some(158890));
        assert_eq!(page.messages.len(), 1);

        let msg = &page.messages[0];
        assert_eq!(msg.message_id, 158891);
        assert_eq!(msg.price_label.as_deref(), Some("R$ 102"));
        assert_eq!(msg.coupons, vec!["GARANTEJA"]);
        assert_eq!(
            msg.photo_url.as_deref(),
            Some("https://cdn1.telesco.pe/deal.jpg")
        );
        assert_eq!(msg.views.as_deref(), Some("2.91K"));
        assert_eq!(msg.candidate_urls, vec!["https://ofertou.ai/D3kU-Kabum"]);
        assert!(msg.text.contains("Jogo Borderlands 4, PS5"));
    }

    #[test]
    fn detects_unavailable_or_private_channel_page() {
        let html = r#"<html><body><div class="tgme_page_description">If you have Telegram, you can view and join @nope right away.</div></body></html>"#;
        let err = parse_channel_html("nope", html).unwrap_err();
        assert!(matches!(err, TelegramError::ChannelUnavailable(ref h) if h == "nope"));
    }
}
