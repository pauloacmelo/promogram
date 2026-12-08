use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use reqwest::header::{ACCEPT, LOCATION, USER_AGENT};
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalUrl {
    pub canonical_url: String,
    pub dedup_key: String,
    pub store_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedUrl {
    pub raw_url: String,
    pub resolved_url: String,
    pub canonical_url: String,
    pub canonical_key: String,
    pub store_name: Option<String>,
}

const BLOCKED_DOMAINS: &[&str] = &[
    "t.me",
    "telegram.me",
    "telegram.dog",
    "linktr.ee",
    "bio.link",
    "beacons.ai",
    "wa.me",
    "whatsapp.com",
    "chat.whatsapp.com",
    "instagram.com",
    "facebook.com",
    "fb.com",
    "twitter.com",
    "x.com",
    "tiktok.com",
    "youtube.com",
    "youtu.be",
    "discord.gg",
    "discord.com",
    "twitch.tv",
];

const REDIRECTOR_SUBDOMAINS: &[&str] = &["go.", "l.", "link.", "oferta.", "ofertas.", "promo."];

const REDIRECT_QUERY_KEYS: &[&str] = &[
    "ued",
    "ulp",
    "murl",
    "redirect",
    "redirect_url",
    "dest",
    "target",
    "goto",
    "u",
    "url",
];

const STRIP_EXACT_PARAMS: &[&str] = &[
    "tag",
    "ascsubtag",
    "linkcode",
    "linkid",
    "camp",
    "creative",
    "creativeasin",
    "smid",
    "ref",
    "ref_",
    "sp_csd",
    "psc",
    "qid",
    "sr",
    "keywords",
    "th",
    "fbclid",
    "gclid",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "yclid",
    "mc_cid",
    "mc_eid",
    "aw_affid",
    "awc",
    "sv1",
    "sv_campaign_id",
    "partner_id",
    "promoter_id",
    "pid",
    "c",
    "is_retargeting",
    "deep_link_value",
    "tracking_id",
    "clickid",
    "click_id",
    "clickref",
    "irgwc",
    "irclickid",
    "source",
    "src",
    "origem",
    "parceiro",
    "epar",
    "opn",
    "seller_id",
    "forceinapp",
    "sp_atk",
    "xptdk",
    "tt",
    "pdp_npi",
    "curpageloguid",
    "spm",
    "sk",
    "aff",
    "affiliate",
    "referrer",
    "referral",
    "via",
    "si",
    "igshid",
    "btn_type",
    "btn_ref",
    "language",
];

const STRIP_PREFIX_PARAMS: &[&str] = &[
    "utm_",
    "pf_rd_",
    "pd_rd_",
    "aff_",
    "affiliate_",
    "awin",
    "af_",
    "matt_",
    "sub_id",
    "subid",
    "share_",
    "algo_",
    "reco_",
    "polycard_",
    "hsa_",
    "pk_",
    "mtm_",
    "oly_",
];

static AMAZON_ASIN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)/(?:dp|gp/product|gp/aw/d|product|exec/obidos/ASIN)/([A-Z0-9]{10})(?:[/?#]|$)")
        .expect("valid amazon asin regex")
});

static ML_CATALOG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)/p/(ML[A-Z]\d+)").expect("valid ml catalog regex"));

static ML_ITEM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(ML[A-Z])-?(\d+)").expect("valid ml item regex"));

static MAGALU_SKU_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)/p/([a-z0-9]+)(?:[/?#]|$)").expect("valid magalu regex"));

static KABUM_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)/produto/(\d+)(?:[/?#]|$)").expect("valid kabum regex"));

static SHOPEE_ITEM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:-i\.(\d+)\.(\d+)|/product/(\d+)/(\d+))").expect("valid shopee regex")
});

static ALIEXPRESS_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)/item/(\d+)(?:\.html)?").expect("valid aliexpress regex"));

static STEAM_APP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)/app/(\d+)").expect("valid steam regex"));

static EPIC_SLUG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:/[a-z]{2}(?:-[a-z]{2})?)?/p/([^/?#]+)").expect("valid epic regex")
});

static PATH_REF_SUFFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)/ref=[^/?#]*").expect("valid ref suffix regex"));

static META_REFRESH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<meta[^>]+http-equiv\s*=\s*["']?refresh["']?[^>]+content\s*=\s*["'][^"']*url\s*=\s*([^"'\s>]+)"#)
        .expect("valid meta refresh regex")
});

static JS_LOC_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:window\.)?location(?:\.href\s*=|\.replace\s*\()\s*["'](https?://[^"']+)["']"#)
        .expect("valid js location regex")
});

static ML_FEATURED_CARD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"https://(?:www|produto)\.mercadolivr?e\.com\.[a-z]{2,3}/[^\s"'<>]+?/p/ML[A-Z]\d+[^\s"'<>]*c_id=/home/card-featured/element[^\s"'<>]*"#)
        .expect("valid ml featured card regex")
});

static ML_ANY_PRODUCT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"https://(?:www|produto)\.mercadolivr?e\.com\.[a-z]{2,3}/(?:[^\s"'<>]+?/p/ML[A-Z]\d+|ML[A-Z]-?\d+)[^\s"'<>]*"#)
        .expect("valid ml any product regex")
});

fn host_matches_domain(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{domain}"))
}

fn strip_www_mobile(host: &str) -> &str {
    let h = host.strip_prefix("www.").unwrap_or(host);
    h.strip_prefix("m.").unwrap_or(h)
}

fn is_self_promo_channel_link(url: &Url, channel_handle: &str) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host_lower = host.to_ascii_lowercase();
    let bare = host_lower.strip_prefix("www.").unwrap_or(&host_lower);

    // Keep redirector subdomains like go.promotom.com.br/PVQGmF
    if REDIRECTOR_SUBDOMAINS.iter().any(|p| bare.starts_with(p)) {
        return false;
    }

    let handle_lower = channel_handle.trim_start_matches('@').to_ascii_lowercase();
    if handle_lower.is_empty() {
        return false;
    }

    let apex_label = bare.split('.').next().unwrap_or("");
    if apex_label == handle_lower {
        let path = url.path().trim_end_matches('/').to_ascii_lowercase();
        if path.is_empty()
            || path == "/t"
            || path.starts_with("/t1")
            || path.starts_with("/grupo")
            || matches!(
                path.as_str(),
                "/links" | "/whatsapp" | "/instagram" | "/vip"
            )
        {
            return true;
        }
    }
    false
}

/// Filter out social/Telegram/self-promo links and return candidate product/deal URLs in order.
pub fn extract_product_urls(links: &[String], channel_handle: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for raw in links {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(parsed) = Url::parse(trimmed) else {
            continue;
        };
        if !matches!(parsed.scheme(), "http" | "https") {
            continue;
        }
        let Some(host) = parsed.host_str() else {
            continue;
        };
        let host_lower = host.to_ascii_lowercase();

        if BLOCKED_DOMAINS
            .iter()
            .any(|dom| host_matches_domain(&host_lower, dom))
        {
            continue;
        }
        if is_self_promo_channel_link(&parsed, channel_handle) {
            continue;
        }

        if seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
        }
    }

    out
}

/// Unwrap affiliate redirect wrappers (`awin1.com?ued=...`, `admitad?ulp=...`, etc.).
pub fn unwrap_affiliate_redirect(url: &Url) -> Option<Url> {
    let host = url.host_str()?.to_ascii_lowercase();
    let is_known_wrapper = host_matches_domain(&host, "awin1.com")
        || host_matches_domain(&host, "admitad.com")
        || host.starts_with("alitems.")
        || host_matches_domain(&host, "fas.st")
        || host_matches_domain(&host, "lomadee.com")
        || host_matches_domain(&host, "linksynergy.com")
        || host_matches_domain(&host, "rakuten.com")
        || host_matches_domain(&host, "rstyle.me")
        || host_matches_domain(&host, "redirectingat.com")
        || host_matches_domain(&host, "anrdoezrs.net")
        || host_matches_domain(&host, "dpbolvw.net")
        || host_matches_domain(&host, "tkqlhce.com")
        || host_matches_domain(&host, "jdoqocy.com");

    // Check explicit redirect parameters
    for (k, v) in url.query_pairs() {
        let key_lower = k.to_ascii_lowercase();
        let candidate_key = if is_known_wrapper {
            REDIRECT_QUERY_KEYS.contains(&key_lower.as_str())
        } else {
            matches!(
                key_lower.as_str(),
                "ued" | "ulp" | "murl" | "redirect" | "redirect_url" | "dest" | "target" | "goto"
            ) || (key_lower == "deep_link_value" && !is_store_product_url(url))
        };

        if candidate_key {
            let trimmed = v.trim();
            if let Ok(inner) = Url::parse(trimmed)
                && matches!(inner.scheme(), "http" | "https")
                && inner.as_str() != url.as_str()
            {
                return Some(inner);
            }
        }
    }

    None
}

fn infer_store_name(bare_host: &str) -> Option<String> {
    if bare_host.starts_with("amazon.") {
        Some("Amazon".to_string())
    } else if bare_host.contains("mercadolivre.") || bare_host.contains("mercadolibre.") {
        Some("Mercado Livre".to_string())
    } else if bare_host.ends_with("magazineluiza.com.br") || bare_host.ends_with("magazinevoce.com.br")
    {
        Some("Magalu".to_string())
    } else if bare_host.ends_with("kabum.com.br") {
        Some("KaBuM!".to_string())
    } else if bare_host.starts_with("shopee.") {
        Some("Shopee".to_string())
    } else if bare_host.contains("aliexpress.") {
        Some("AliExpress".to_string())
    } else if bare_host == "store.steampowered.com" {
        Some("Steam".to_string())
    } else if bare_host == "store.epicgames.com" {
        Some("Epic Games".to_string())
    } else if bare_host.ends_with("americanas.com.br") {
        Some("Americanas".to_string())
    } else if bare_host.ends_with("casasbahia.com.br") {
        Some("Casas Bahia".to_string())
    } else if bare_host.ends_with("pichau.com.br") {
        Some("Pichau".to_string())
    } else if bare_host.ends_with("terabyteshop.com.br") {
        Some("Terabyte".to_string())
    } else if bare_host.ends_with("netshoes.com.br") {
        Some("Netshoes".to_string())
    } else if bare_host.ends_with("shein.com") {
        Some("SHEIN".to_string())
    } else {
        None
    }
}

fn canonicalize_store_product(url: &Url) -> Option<CanonicalUrl> {
    let host_lower = url.host_str()?.to_ascii_lowercase();
    let bare_host = strip_www_mobile(&host_lower);
    let path = url.path();

    // 1. Amazon
    if bare_host.starts_with("amazon.")
        && let Some(caps) = AMAZON_ASIN_RE.captures(path)
    {
        let asin = caps[1].to_ascii_uppercase();
        return Some(CanonicalUrl {
            canonical_url: format!("https://www.{bare_host}/dp/{asin}"),
            dedup_key: format!("amazon:{bare_host}:{asin}"),
            store_name: Some("Amazon".to_string()),
        });
    }

    // 2. Mercado Livre / Mercado Libre
    if bare_host.contains("mercadolivre.") || bare_host.contains("mercadolibre.") {
        let root = bare_host
            .strip_prefix("produto.")
            .or_else(|| bare_host.strip_prefix("lista."))
            .or_else(|| bare_host.strip_prefix("oferta."))
            .unwrap_or(bare_host);

        if !path.starts_with("/social/") {
            if let Some(caps) = ML_CATALOG_RE.captures(path) {
                let id = caps[1].to_ascii_uppercase();
                return Some(CanonicalUrl {
                    canonical_url: format!("https://www.{root}/p/{id}"),
                    dedup_key: format!("ml:{root}:{id}"),
                    store_name: Some("Mercado Livre".to_string()),
                });
            }
            if let Some(caps) = ML_ITEM_RE.captures(path) {
                let prefix = caps[1].to_ascii_uppercase();
                let num = &caps[2];
                let id = format!("{prefix}{num}");
                return Some(CanonicalUrl {
                    canonical_url: format!("https://produto.{root}/{prefix}-{num}"),
                    dedup_key: format!("ml:{root}:{id}"),
                    store_name: Some("Mercado Livre".to_string()),
                });
            }
            for (k, v) in url.query_pairs() {
                if k == "wid"
                    && let Some(caps) = ML_ITEM_RE.captures(&v)
                {
                    let id = format!("{}{}", caps[1].to_ascii_uppercase(), &caps[2]);
                    return Some(CanonicalUrl {
                        canonical_url: format!("https://www.{root}/p/{id}"),
                        dedup_key: format!("ml:{root}:{id}"),
                        store_name: Some("Mercado Livre".to_string()),
                    });
                }
            }
        }
    }

    // 3. Magalu (magazineluiza.com.br / magazinevoce.com.br)
    if (bare_host.ends_with("magazineluiza.com.br") || bare_host.ends_with("magazinevoce.com.br"))
        && let Some(caps) = MAGALU_SKU_RE.captures(path)
    {
        let sku = caps[1].to_ascii_lowercase();
        return Some(CanonicalUrl {
            canonical_url: format!("https://www.magazineluiza.com.br/p/{sku}"),
            dedup_key: format!("magalu:{sku}"),
            store_name: Some("Magalu".to_string()),
        });
    }

    // 4. KaBuM!
    if bare_host.ends_with("kabum.com.br")
        && let Some(caps) = KABUM_ID_RE.captures(path)
    {
        let id = &caps[1];
        return Some(CanonicalUrl {
            canonical_url: format!("https://www.kabum.com.br/produto/{id}"),
            dedup_key: format!("kabum:{id}"),
            store_name: Some("KaBuM!".to_string()),
        });
    }

    // 5. Shopee
    if bare_host.starts_with("shopee.")
        && let Some(caps) = SHOPEE_ITEM_RE.captures(path)
    {
        let (shop, item) = if let (Some(s), Some(i)) = (caps.get(1), caps.get(2)) {
            (s.as_str(), i.as_str())
        } else {
            (caps[3].as_ref(), caps[4].as_ref())
        };
        return Some(CanonicalUrl {
            canonical_url: format!("https://{bare_host}/product/{shop}/{item}"),
            dedup_key: format!("shopee:{bare_host}:{shop}:{item}"),
            store_name: Some("Shopee".to_string()),
        });
    }

    // 6. AliExpress
    if bare_host.contains("aliexpress.")
        && let Some(caps) = ALIEXPRESS_ID_RE.captures(path)
    {
        let id = &caps[1];
        return Some(CanonicalUrl {
            canonical_url: format!("https://www.aliexpress.com/item/{id}.html"),
            dedup_key: format!("aliexpress:{id}"),
            store_name: Some("AliExpress".to_string()),
        });
    }

    // 7. Steam
    if bare_host == "store.steampowered.com"
        && let Some(caps) = STEAM_APP_RE.captures(path)
    {
        let id = &caps[1];
        return Some(CanonicalUrl {
            canonical_url: format!("https://store.steampowered.com/app/{id}"),
            dedup_key: format!("steam:{id}"),
            store_name: Some("Steam".to_string()),
        });
    }

    // 8. Epic Games
    if bare_host == "store.epicgames.com"
        && let Some(caps) = EPIC_SLUG_RE.captures(path)
    {
        let slug = caps[1].to_ascii_lowercase();
        return Some(CanonicalUrl {
            canonical_url: format!("https://store.epicgames.com/p/{slug}"),
            dedup_key: format!("epic:{slug}"),
            store_name: Some("Epic Games".to_string()),
        });
    }

    None
}

fn is_store_product_url(url: &Url) -> bool {
    canonicalize_store_product(url).is_some()
}

/// Returns true if the URL already represents a canonicalizable store product page
/// and therefore needs zero network redirect hops.
pub fn is_already_direct_product(raw: &str) -> bool {
    let Ok(mut cur) = Url::parse(raw.trim()) else {
        return false;
    };
    for _ in 0..4 {
        if let Some(next) = unwrap_affiliate_redirect(&cur) {
            cur = next;
        } else {
            break;
        }
    }
    is_store_product_url(&cur)
}

fn should_strip_query_param(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    if STRIP_EXACT_PARAMS.contains(&lower.as_str()) {
        return true;
    }
    STRIP_PREFIX_PARAMS
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

/// Strip affiliate parameters and produce canonical URL + stable dedup key.
pub fn canonicalize_url(raw: &str) -> CanonicalUrl {
    let trimmed = raw.trim();
    let Ok(mut url) = Url::parse(trimmed) else {
        return CanonicalUrl {
            canonical_url: trimmed.to_string(),
            dedup_key: format!("url:{trimmed}"),
            store_name: None,
        };
    };

    for _ in 0..4 {
        if let Some(next) = unwrap_affiliate_redirect(&url) {
            url = next;
        } else {
            break;
        }
    }

    if let Some(store_canon) = canonicalize_store_product(&url) {
        return store_canon;
    }

    // Generic referral-stripping fallback
    url.set_fragment(None);
    let host_lower = url.host_str().unwrap_or("").to_ascii_lowercase();
    let bare_host = strip_www_mobile(&host_lower).to_string();
    let store_name = infer_store_name(&bare_host);

    let cleaned_path = PATH_REF_SUFFIX_RE.replace_all(url.path(), "").to_string();
    let trimmed_path = if cleaned_path.len() > 1 {
        cleaned_path.trim_end_matches('/').to_string()
    } else if cleaned_path.is_empty() {
        "/".to_string()
    } else {
        cleaned_path
    };

    let mut kept_params: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| !should_strip_query_param(k))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    kept_params.sort();

    let mut canonical = url.clone();
    if !host_lower.is_empty() {
        let _ = canonical.set_host(Some(&host_lower));
    }
    canonical.set_path(&trimmed_path);
    if kept_params.is_empty() {
        canonical.set_query(None);
    } else {
        let mut ser = canonical.query_pairs_mut();
        ser.clear();
        for (k, v) in &kept_params {
            ser.append_pair(k, v);
        }
    }

    let query_part = canonical
        .query()
        .map(|q| format!("?{q}"))
        .unwrap_or_default();
    let path_for_key = if trimmed_path == "/" {
        String::new()
    } else {
        trimmed_path
    };

    CanonicalUrl {
        canonical_url: canonical.to_string(),
        dedup_key: format!("url:{bare_host}{path_for_key}{query_part}"),
        store_name,
    }
}

fn extract_ml_social_product(html: &str) -> Option<String> {
    let unescaped = html.replace("&amp;", "&");
    if let Some(m) = ML_FEATURED_CARD_RE.find(&unescaped) {
        return Some(m.as_str().to_string());
    }
    if let Some(m) = ML_ANY_PRODUCT_RE.find(&unescaped) {
        return Some(m.as_str().to_string());
    }
    None
}

fn extract_html_redirect(current: &Url, html: &str) -> Option<Url> {
    if let Some(caps) = META_REFRESH_RE.captures(html)
        && let Ok(next) = current.join(caps[1].trim())
        && matches!(next.scheme(), "http" | "https")
        && next.as_str() != current.as_str()
    {
        return Some(next);
    }
    if html.len() < 16_384
        && let Some(caps) = JS_LOC_RE.captures(html)
        && let Ok(next) = current.join(caps[1].trim())
        && matches!(next.scheme(), "http" | "https")
        && next.as_str() != current.as_str()
    {
        return Some(next);
    }
    None
}

/// Resolve shortened links and affiliate redirects without following past WAF 403/429 responses.
pub async fn resolve_url_redirects(client: &reqwest::Client, raw_url: &str) -> ResolvedUrl {
    let mut current = raw_url.trim().to_string();

    for _hop in 0..8 {
        if let Ok(mut parsed) = Url::parse(&current) {
            let mut unwrapped = false;
            for _ in 0..4 {
                if let Some(next) = unwrap_affiliate_redirect(&parsed) {
                    parsed = next;
                    unwrapped = true;
                } else {
                    break;
                }
            }
            if unwrapped {
                current = parsed.to_string();
            }
        }

        if is_already_direct_product(&current) {
            break;
        }

        let Ok(parsed_cur) = Url::parse(&current) else {
            break;
        };

        let resp = match client
            .get(parsed_cur.clone())
            .header(
                USER_AGENT,
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            )
            .header(ACCEPT, "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await
        {
            Ok(r) => r,
            Err(_) => break,
        };

        let status = resp.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok())
                && let Ok(next) = parsed_cur.join(loc.trim())
                && matches!(next.scheme(), "http" | "https")
            {
                let next_str = next.to_string();
                if next_str == current {
                    break;
                }
                current = next_str;
                continue;
            }
            break;
        }

        // Preserve destination URL reached via previous redirects if retailer WAF blocks bot GET.
        if matches!(status, 403 | 429 | 503) {
            break;
        }

        if resp.status().is_success() {
            let path = parsed_cur.path();
            let is_ml_social = path.starts_with("/social/") && !path.contains("/lists/");

            let content_type = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_ascii_lowercase();

            if (content_type.is_empty() || content_type.contains("html"))
                && let Ok(bytes) = resp.bytes().await
            {
                let slice = &bytes[..bytes.len().min(512 * 1024)];
                let body = String::from_utf8_lossy(slice);
                if is_ml_social
                    && let Some(product_url) = extract_ml_social_product(&body)
                {
                    current = product_url;
                    break;
                }
                if slice.len() < 64 * 1024
                    && let Some(next) = extract_html_redirect(&parsed_cur, &body)
                {
                    current = next.to_string();
                    continue;
                }
            }
        }

        break;
    }

    let canon = canonicalize_url(&current);
    ResolvedUrl {
        raw_url: raw_url.trim().to_string(),
        resolved_url: current,
        canonical_url: canon.canonical_url,
        canonical_key: canon.dedup_key,
        store_name: canon.store_name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonicalizes_amazon_across_tags_slugs_and_refs() {
        let a = canonicalize_url(
            "https://www.amazon.com.br/dp/B0FWMMWH5T?smid=A1ZZFT5FULY4LN&tag=promotom05-20",
        );
        let b = canonicalize_url(
            "https://amazon.com.br/Martelete-Bosch-GBH/dp/B0FWMMWH5T/ref=sr_1_1?tag=nerdofertas-20&utm_source=tg",
        );
        assert_eq!(a.canonical_url, "https://www.amazon.com.br/dp/B0FWMMWH5T");
        assert_eq!(a.dedup_key, "amazon:amazon.com.br:B0FWMMWH5T");
        assert_eq!(a.store_name.as_deref(), Some("Amazon"));
        assert_eq!(a, b);
    }

    #[test]
    fn canonicalizes_mercado_livre_and_strips_matt_tracking() {
        let a = canonicalize_url(
            "https://www.mercadolivre.com.br/stronger-with-you-edt-100ml-travel-size-15ml/p/MLB66715465?pdp_filters=item_id%3AMLB5182535619&matt_event_ts=1796&matt_tool=38634560#polycard_client=recos",
        );
        let b = canonicalize_url(
            "https://www.mercadolivre.com.br/outro-slug/p/MLB66715465?matt_word=nerdofertas&matt_tool=999",
        );
        assert_eq!(
            a.canonical_url,
            "https://www.mercadolivre.com.br/p/MLB66715465"
        );
        assert_eq!(a.dedup_key, "ml:mercadolivre.com.br:MLB66715465");
        assert_eq!(a, b);

        let c = canonicalize_url(
            "https://produto.mercadolivre.com.br/MLB-4434983677-perfume-armani-_JM?matt_tool=123",
        );
        assert_eq!(
            c.canonical_url,
            "https://produto.mercadolivre.com.br/MLB-4434983677"
        );
        assert_eq!(c.dedup_key, "ml:mercadolivre.com.br:MLB4434983677");
    }

    #[test]
    fn canonicalizes_magalu_and_ignores_deep_link_value_when_direct() {
        let a = canonicalize_url(
            "https://www.magazineluiza.com.br/suporte-de-mesa-articulado/p/hc8887d117/in/smor?utm_source=divulgador&partner_id=3440&promoter_id=895037&deep_link_value=https%3A%2F%2Fwww.magazineluiza.com.br%2Fsuporte%2Fp%2Fhc8887d117",
        );
        let b = canonicalize_url(
            "https://www.magazinevoce.com.br/magazinepromotom/suporte/p/HC8887D117/in/smor/?c=123",
        );
        assert_eq!(
            a.canonical_url,
            "https://www.magazineluiza.com.br/p/hc8887d117"
        );
        assert_eq!(a.dedup_key, "magalu:hc8887d117");
        assert_eq!(a.store_name.as_deref(), Some("Magalu"));
        assert_eq!(a, b);
    }

    #[test]
    fn unwraps_awin_and_canonicalizes_kabum() {
        let a = canonicalize_url(
            "https://www.awin1.com/cread.php?awinmid=17729&awinaffid=999047&clickref=default&ued=https%3A%2F%2Fwww.kabum.com.br%2Fproduto%2F908152%2Fjogo-borderlands-4-ps5-tt000265ps5",
        );
        let b = canonicalize_url(
            "https://www.kabum.com.br/produto/908152/borderlands-4?aw_affid=1408527&utm_source=AWIN&awc=17729_123",
        );
        assert_eq!(a.canonical_url, "https://www.kabum.com.br/produto/908152");
        assert_eq!(a.dedup_key, "kabum:908152");
        assert_eq!(a.store_name.as_deref(), Some("KaBuM!"));
        assert_eq!(a, b);
    }

    #[test]
    fn canonicalizes_shopee_aliexpress_steam_and_epic() {
        let sh = canonicalize_url(
            "https://shopee.com.br/Fone-Bluetooth-i.123456.789012345?sp_atk=abc&xptdk=def",
        );
        assert_eq!(sh.dedup_key, "shopee:shopee.com.br:123456:789012345");

        let ali = canonicalize_url(
            "https://pt.aliexpress.com/item/1005007123456789.html?spm=a2g0o.home.0.0&aff_fcid=xyz",
        );
        assert_eq!(ali.dedup_key, "aliexpress:1005007123456789");

        let steam = canonicalize_url("https://store.steampowered.com/app/1091500/Cyberpunk_2077/?utm_source=tg");
        assert_eq!(steam.dedup_key, "steam:1091500");

        let epic = canonicalize_url("https://store.epicgames.com/pt-BR/p/julai-03ca17?lang=pt-BR");
        assert_eq!(epic.dedup_key, "epic:julai-03ca17");
    }

    #[test]
    fn generic_fallback_strips_tracking_and_sorts_query() {
        let a = canonicalize_url("https://www.loja.com.br/oferta/ref=123?utm_source=tg&sku=99&b=2&a=1&fbclid=xyz#top");
        let b = canonicalize_url("https://loja.com.br/oferta/?a=1&b=2&sku=99&gclid=999");
        assert_eq!(a.dedup_key, "url:loja.com.br/oferta?a=1&b=2&sku=99");
        assert_eq!(a.dedup_key, b.dedup_key);

        let amz_promo = canonicalize_url(
            "https://www.amazon.com.br/promotion/psp/A1MARJ2EAVGHW8?linkCode=ll1&tag=nerd-ofertas-20&linkId=eaf1d9&ref_=as_li_ss_tl&ascsubtag=srctok&btn_type=ss&btn_ref=srctok2&language=pt-BR",
        );
        assert_eq!(
            amz_promo.canonical_url,
            "https://www.amazon.com.br/promotion/psp/A1MARJ2EAVGHW8"
        );
        assert_eq!(amz_promo.store_name.as_deref(), Some("Amazon"));
    }

    #[test]
    fn filters_non_product_links_but_preserves_redirectors() {
        let links = vec![
            "https://ofertou.ai/D3kU-Kabum".to_string(),
            "https://go.promotom.com.br/PVQGmF".to_string(),
            "https://nerdofertas.com/t".to_string(),
            "https://nerdofertas.com/t1edited".to_string(),
            "https://t.me/promotom".to_string(),
            "https://linktr.ee/promotom".to_string(),
            "https://instagram.com/promotom".to_string(),
        ];
        let filtered = extract_product_urls(&links, "nerdofertas");
        assert_eq!(
            filtered,
            vec![
                "https://ofertou.ai/D3kU-Kabum",
                "https://go.promotom.com.br/PVQGmF"
            ]
        );
    }

    #[test]
    fn direct_product_detection_skips_shorteners_and_ml_social() {
        assert!(is_already_direct_product(
            "https://www.amazon.com.br/dp/B07JR6JH62?tag=promotom05-20"
        ));
        assert!(is_already_direct_product(
            "https://www.awin1.com/cread.php?ued=https%3A%2F%2Fwww.kabum.com.br%2Fproduto%2F908152"
        ));
        assert!(!is_already_direct_product("https://cutt.ly/hyHTlyzx"));
        assert!(!is_already_direct_product(
            "https://www.mercadolivre.com.br/social/promotom?matt_tool=123"
        ));
    }
}
