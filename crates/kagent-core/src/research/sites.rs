//! Addresses and sites of a research (research.md section 4). Pure. This is for the limits and the owner's site lists; what may be fetched at
//! all is the egress guard's decision (web.md section 1).

/// The owner's lists: only these sites, never those. Host names, a subdomain counts with its name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SiteRules {
    only: Vec<String>,
    without: Vec<String>,
}

/// Host names in each list.
pub const MAX_SITES: usize = 20;

fn host_name(raw: &str) -> Result<String, String> {
    let host = raw.trim().trim_end_matches('.').to_lowercase();
    let label = |l: &str| !l.is_empty() && l.len() <= 63 && l.chars().all(|c| c.is_alphanumeric() || c == '-');
    if host.len() > 253 || !host.contains('.') || !host.split('.').all(label) {
        return Err(format!("not a site name: {:?} (write it like example.com)", raw.chars().take(80).collect::<String>()));
    }
    Ok(host)
}

impl SiteRules {
    pub fn new(only: &[String], without: &[String]) -> Result<Self, String> {
        if only.len() > MAX_SITES || without.len() > MAX_SITES {
            return Err(format!("at most {MAX_SITES} sites in a list"));
        }
        let read = |list: &[String]| list.iter().map(|s| host_name(s)).collect::<Result<Vec<_>, _>>();
        Ok(Self { only: read(only)?, without: read(without)? })
    }

    /// May a page at `url` be read? An address with no readable host may not.
    pub fn allows(&self, url: &str) -> bool {
        let Some(host) = host_of(url) else { return false };
        let under = |name: &String| host == *name || host.strip_suffix(name.as_str()).is_some_and(|rest| rest.ends_with('.'));
        !self.without.iter().any(under) && (self.only.is_empty() || self.only.iter().any(under))
    }
}

/// The host of an http or https address, in lower case; none for anything else, for a user name in it and for characters no address has.
pub fn host_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) || url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.contains('@') {
        return None;
    }
    let host = match authority.strip_prefix('[') {
        Some(six) => six.split_once(']')?.0,
        None => authority.split(':').next()?,
    };
    let host = host.trim_end_matches('.').to_lowercase();
    (!host.is_empty()).then_some(host)
}

/// The site a host belongs to: a guess for the limit of pages per site, never for a guard.
pub fn site_of(host: &str) -> String {
    let labels: Vec<&str> = host.split('.').collect();
    if host.contains(':') || labels.len() < 3 || labels.iter().all(|l| l.chars().all(|c| c.is_ascii_digit())) {
        return host.to_string();
    }
    let (last, second) = (labels[labels.len() - 1], labels[labels.len() - 2]);
    let take = if last.chars().count() == 2 && second.chars().count() <= 3 { 3 } else { 2 };
    labels[labels.len() - take..].join(".")
}

/// The same page written another way has the same key: no fragment, no tracking words, no last slash, the host in lower case.
pub fn key_of(url: &str) -> Option<String> {
    let host = host_of(url)?;
    let rest = url.split_once("://")?.1;
    let rest = rest.split('#').next()?;
    let path_at = rest.find(['/', '?']).unwrap_or(rest.len());
    let port = rest[..path_at].rsplit_once(':').map(|(_, p)| p).filter(|p| p.chars().all(|c| c.is_ascii_digit()) && !matches!(*p, "80" | "443" | ""));
    let (path, query) = rest[path_at..].split_once('?').unwrap_or((&rest[path_at..], ""));
    let tracking = |p: &str| p.starts_with("utm_") || p.starts_with("fbclid=") || p.starts_with("gclid=");
    let query: Vec<&str> = query.split('&').filter(|p| !p.is_empty() && !tracking(p)).collect();
    let mut key = host.strip_prefix("www.").unwrap_or(&host).to_string();
    if let Some(port) = port {
        key.push_str(&format!(":{port}"));
    }
    key.push_str(path.trim_end_matches('/'));
    if !query.is_empty() {
        key.push_str(&format!("?{}", query.join("&")));
    }
    Some(key)
}

/// The http and https addresses written in the owner's question.
pub fn addresses_in(question: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in question.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"')) {
        let word = word.trim_start_matches(['(', '\'']).trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '\'']);
        if host_of(word).is_some() && !out.iter().any(|u| u == word) {
            out.push(word.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(only: &[&str], without: &[&str]) -> SiteRules {
        let own = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        SiteRules::new(&own(only), &own(without)).unwrap()
    }

    #[test]
    fn hosts_and_sites() {
        for (url, host) in [
            ("https://News.Example.com/a?b#c", Some("news.example.com")),
            ("http://example.com:8080", Some("example.com")),
            ("http://[::1]:80/x", Some("::1")),
            ("https://user@example.com/", None),
            ("https://example.com\\@evil.org/", None),
            ("ftp://example.com/", None),
            ("example.com", None),
            ("https:///x", None),
        ] {
            assert_eq!(host_of(url).as_deref(), host, "{url}");
        }
        for (host, site) in [("news.ibm.com", "ibm.com"), ("www.example.co.uk", "example.co.uk"), ("a.b.example.org", "example.org"), ("example.si", "example.si"), ("10.0.0.7", "10.0.0.7")] {
            assert_eq!(site_of(host), site);
        }
    }

    #[test]
    fn the_owners_lists_count_subdomains_and_no_lookalikes() {
        let r = rules(&["example.com"], &["ads.example.com"]);
        assert!(r.allows("https://example.com/a") && r.allows("https://docs.example.com/a"));
        for no in ["https://ads.example.com/", "https://x.ads.example.com/", "https://notexample.com/", "https://example.com.evil.org/", "nonsense"] {
            assert!(!r.allows(no), "{no}");
        }
        assert!(rules(&[], &[]).allows("https://anything.org/"));
        assert!(SiteRules::new(&["https://example.com/x".into()], &[]).is_err());
        assert!(SiteRules::new(&vec!["a.com".to_string(); 21], &[]).is_err());
    }

    #[test]
    fn one_page_has_one_key() {
        let same = ["https://www.example.com/a/", "http://example.com/a#part", "https://example.com:443/a?utm_source=x&fbclid=1"];
        assert!(same.iter().all(|u| key_of(u).as_deref() == Some("example.com/a")), "{:?}", same.map(key_of));
        assert_ne!(key_of("https://example.com/a?id=1"), key_of("https://example.com/a?id=2"));
        assert_ne!(key_of("https://example.com:8080/a"), key_of("https://example.com/a"));
        assert_eq!(addresses_in("Compare (https://a.org/x) and https://b.org/y?z=1, please. Not ftp://c.org."), ["https://a.org/x", "https://b.org/y?z=1"]);
    }
}
