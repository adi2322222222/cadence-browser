use url::{Url, form_urlencoded};

/// Parts of an address that only tell a site which ad, email or post someone clicked, or who
/// they are. Sites work without them.
const CODES: [&str; 41] = [
    // Google
    "gclid",
    "gclsrc",
    "dclid",
    "gbraid",
    "wbraid",
    "srsltid",
    "_ga",
    "_gl",
    // Meta
    "fbclid",
    "igsh",
    "igshid",
    "mibextid",
    // Microsoft, X, TikTok, LinkedIn, Reddit, Yandex, Pinterest, Snapchat
    "msclkid",
    "twclid",
    "ttclid",
    "li_fat_id",
    "rdt_cid",
    "yclid",
    "ysclid",
    "_openstat",
    "epik",
    "sccid",
    // Email and marketing services
    "mc_cid",
    "mc_eid",
    "mkt_tok",
    "_hsenc",
    "_hsmi",
    "__hssc",
    "__hstc",
    "__hsfp",
    "hsctatracking",
    "vero_conv",
    "vero_id",
    "oly_anon_id",
    "oly_enc_id",
    "wickedid",
    "rb_clickid",
    "s_cid",
    "ml_subscriber",
    "ml_subscriber_hash",
    "irclickid",
];

/// Returns the address without tracking codes, or `None` if it has none.
pub fn without_tracking_codes(url: &Url) -> Option<Url> {
    let query = url.query()?;
    // Work on the raw text, so that everything we keep stays exactly as the site wrote it.
    let kept: Vec<&str> = query.split('&').filter(|part| !is_tracking_code(part)).collect();
    let kept = kept.join("&");
    if kept.len() == query.len() {
        return None;
    }
    let mut clean = url.clone();
    clean.set_query((!kept.is_empty()).then_some(kept.as_str()));
    Some(clean)
}

fn is_tracking_code(part: &str) -> bool {
    // A website can also write `utm%5Fsource`, which means the same.
    let Some((name, _)) = form_urlencoded::parse(part.as_bytes()).next() else { return false };
    let name = name.to_ascii_lowercase();
    name.starts_with("utm_") || CODES.contains(&name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(url: &str) -> Option<String> {
        without_tracking_codes(&Url::parse(url).unwrap()).map(Into::into)
    }

    #[test]
    fn removes_only_the_tracking_codes() {
        assert_eq!(
            clean("https://example.com/a?id=7&utm_source=news&FBCLID=x&b=%20+c#top").as_deref(),
            Some("https://example.com/a?id=7&b=%20+c#top")
        );
        assert_eq!(clean("https://example.com/?gclid=1").as_deref(), Some("https://example.com/"));
        assert_eq!(
            clean("https://example.com/?a%5Fb=%5F&utm%5fsource=x&%67clid").as_deref(),
            Some("https://example.com/?a%5Fb=%5F")
        );
    }

    #[test]
    fn leaves_other_addresses_alone() {
        assert_eq!(clean("https://example.com/"), None);
        assert_eq!(clean("https://example.com/?"), None);
        assert_eq!(clean("https://example.com/?a=1&&b"), None);
        assert_eq!(clean("https://example.com/?next=https://x.example/?gclid"), None);
        assert_eq!(clean("https://example.com/#utm_source=a"), None);
    }

    #[test]
    fn a_cleaned_address_stays_clean() {
        let url = clean("https://example.com/?utm_a=1&&utm_b=2").unwrap();
        assert_eq!(clean(&url), None);
    }
}
