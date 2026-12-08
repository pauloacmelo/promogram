use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use crate::model::AlertKeyword;

static PRICE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:R\$\s*\d{1,3}(?:\.\d{3})*(?:,\d{1,2})?|R\$\s*\d+(?:,\d{1,2})?|\$\s*\d+(?:,\d{3})*(?:\.\d{1,2})?|€\s*\d+(?:[.,]\d{1,2})?)")
        .expect("valid price regex")
});

static COUPON_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i:cupom|coupon|c[oó]digo)(?:\s+[a-zA-ZÀ-ÿ]+){0,2}\s*[:\-]\s*([A-Za-z0-9_-]{3,24})\b|(?i:cupom|coupon|c[oó]digo)\s+([A-Z0-9_-]{3,24})\b",
    )
    .expect("valid coupon regex")
});

/// Normalize text for accent-insensitive, case-insensitive keyword matching.
///
/// Replaces `-`, `_`, `/` with spaces and collapses whitespace after NFKD diacritic stripping.
pub fn normalize_for_match(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_space = true;

    for ch in input.nfkd() {
        if is_combining_mark(ch) {
            continue;
        }
        let mapped = match ch {
            '-' | '_' | '/' | '\n' | '\r' | '\t' => ' ',
            other => other,
        };
        for lc in mapped.to_lowercase() {
            if lc.is_whitespace() {
                if !prev_space {
                    out.push(' ');
                    prev_space = true;
                }
            } else {
                out.push(lc);
                prev_space = false;
            }
        }
    }

    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn compact_alnum(input: &str) -> String {
    input
        .nfkd()
        .filter(|ch| !is_combining_mark(*ch))
        .flat_map(|ch| ch.to_lowercase())
        .filter(|ch| ch.is_alphanumeric())
        .collect()
}

/// Returns true if a single keyword matches the haystack (accent/case/hyphen-insensitive).
pub fn keyword_matches_text(haystack_norm: &str, haystack_compact: &str, keyword: &str) -> bool {
    let kw_norm = normalize_for_match(keyword);
    if kw_norm.is_empty() {
        return false;
    }
    if haystack_norm.contains(&kw_norm) {
        return true;
    }
    // Also match when user enters e.g. "microondas" against "Micro-ondas",
    // or "rtx4070" against "RTX 4070".
    let kw_compact = compact_alnum(keyword);
    kw_compact.len() >= 3 && haystack_compact.contains(&kw_compact)
}

/// Evaluate all enabled alert keywords against deal text, canonical URL, and store name.
pub fn match_keywords(
    text: &str,
    canonical_url: Option<&str>,
    store_name: Option<&str>,
    keywords: &[AlertKeyword],
) -> Vec<String> {
    if keywords.is_empty() {
        return Vec::new();
    }

    let mut combined = String::with_capacity(
        text.len()
            + canonical_url.map_or(0, str::len)
            + store_name.map_or(0, str::len)
            + 4,
    );
    combined.push_str(text);
    if let Some(store) = store_name {
        combined.push(' ');
        combined.push_str(store);
    }
    if let Some(url) = canonical_url {
        combined.push(' ');
        combined.push_str(url);
    }

    let norm = normalize_for_match(&combined);
    let compact = compact_alnum(&combined);

    let mut matched = Vec::new();
    for kw in keywords {
        if !kw.enabled {
            continue;
        }
        let target = if kw.normalized.is_empty() {
            normalize_for_match(&kw.keyword)
        } else {
            kw.normalized.clone()
        };
        if !target.is_empty()
            && (norm.contains(&target)
                || {
                    let kw_c = compact_alnum(&kw.keyword);
                    kw_c.len() >= 3 && compact.contains(&kw_c)
                })
        {
            matched.push(kw.keyword.clone());
        }
    }
    matched
}

/// Extract the first currency price expression from a deal post.
pub fn extract_price(text: &str) -> Option<String> {
    PRICE_REGEX
        .find(text)
        .map(|m| m.as_str().split_whitespace().collect::<Vec<_>>().join(" "))
}

fn is_valid_coupon_token(token: &str) -> bool {
    let trimmed = token.trim();
    if !(3..=28).contains(&trimmed.len()) {
        return false;
    }
    if trimmed.contains(char::is_whitespace) {
        return false;
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return false;
    }
    // Avoid treating bare numbers or generic words like "http" as coupons
    if trimmed.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    !matches!(
        lower.as_str(),
        "http" | "https" | "app" | "cupom" | "coupon" | "codigo" | "anuncio" | "off"
    )
}

/// Extract deduplicated coupon codes from HTML `<code>` tokens and text patterns.
pub fn extract_coupons(text: &str, html_code_tokens: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for token in html_code_tokens {
        let candidate = token.trim();
        if is_valid_coupon_token(candidate) && seen.insert(candidate.to_ascii_uppercase()) {
            out.push(candidate.to_string());
        }
    }

    for caps in COUPON_REGEX.captures_iter(text) {
        if let Some(m) = caps.get(1).or_else(|| caps.get(2)) {
            let candidate = m.as_str().trim();
            if is_valid_coupon_token(candidate) && seen.insert(candidate.to_ascii_uppercase()) {
                out.push(candidate.to_string());
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    fn mk_kw(id: i64, keyword: &str, enabled: bool) -> AlertKeyword {
        AlertKeyword {
            id,
            keyword: keyword.to_string(),
            normalized: normalize_for_match(keyword),
            enabled,
            match_count: 0,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn normalize_strips_accents_and_punctuation() {
        assert_eq!(normalize_for_match("Osciloscópio"), "osciloscopio");
        assert_eq!(normalize_for_match("Micro-ondas  33L"), "micro ondas 33l");
        assert_eq!(normalize_for_match("PS5 / RTX_4070"), "ps5 rtx 4070");
    }

    #[test]
    fn match_keywords_handles_accents_case_hyphens_and_disabled() {
        let keywords = vec![
            mk_kw(1, "osciloscopio", true),
            mk_kw(2, "microondas", true),
            mk_kw(3, "ps5", true),
            mk_kw(4, "monitor", false),
        ];

        let hits = match_keywords(
            "Osciloscópio Digital Hantek + Micro-ondas 33L Philco + Monitor LG + Jogo PS5",
            Some("https://www.amazon.com.br/dp/B0F8PB2JXY"),
            Some("Amazon"),
            &keywords,
        );

        assert_eq!(hits, vec!["osciloscopio", "microondas", "ps5"]);
    }

    #[test]
    fn match_keywords_matches_store_and_url() {
        let keywords = vec![mk_kw(1, "kabum", true), mk_kw(2, "b07jr6jh62", true)];
        let hits = match_keywords(
            "Esmerilhadeira Bosch",
            Some("https://www.amazon.com.br/dp/B07JR6JH62"),
            Some("KaBuM!"),
            &keywords,
        );
        assert_eq!(hits, vec!["kabum", "b07jr6jh62"]);
    }

    #[test]
    fn extract_price_parses_brl_and_usd() {
        assert_eq!(extract_price("R$ 477\n-Resgate cupom"), Some("R$ 477".into()));
        assert_eq!(
            extract_price("Oferta R$ 1.588,90 hoje"),
            Some("R$ 1.588,90".into())
        );
        assert_eq!(extract_price("Apenas R$ 0,20!"), Some("R$ 0,20".into()));
        assert_eq!(extract_price("Deal $49.99"), Some("$49.99".into()));
        assert_eq!(extract_price("Sem preço informado"), None);
    }

    #[test]
    fn extract_coupons_combines_code_tags_and_text() {
        let coupons = extract_coupons(
            "R$ 106\n-CUPOM: FERIAS20\n-Cupom extra: NATALINA12",
            &["FERIAS20".to_string(), "PROMO50".to_string()],
        );
        assert_eq!(coupons, vec!["FERIAS20", "PROMO50", "NATALINA12"]);
    }
}
