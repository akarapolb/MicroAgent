//! Addresses: where a link leads, and which ones the browser may open at all.

use microagent::{normalize_address, site_of};

/// Where a link or a button leads, once its address is read against the page's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A web page, as a full, normalized address.
    Web(String),
    /// Another kind of address, such as `mailto:` or `javascript:`; the scheme is in lower case.
    Other { scheme: String, address: String },
    /// No address at all.
    Nothing,
}

/// Reads a link's address against the address of the page it is on, as a browser does: `/a`,
/// `?q=1`, `#top`, `b/c` and `//host/x` all become full addresses.
pub fn resolve(href: &str, base: &str) -> Target {
    let h = href.trim();
    if h.is_empty() {
        return Target::Nothing;
    }
    if let Some(rest) = h.strip_prefix("//") {
        let scheme = base.split_once("://").map(|(s, _)| s).unwrap_or("https");
        return Target::Web(normalize_address(&format!("{scheme}://{rest}")));
    }
    let scheme_end = h.find(':').filter(|&i| i > 0 && h[..i].chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) && h[..i].starts_with(|c: char| c.is_ascii_alphabetic()));
    if let Some(i) = scheme_end {
        let scheme = h[..i].to_ascii_lowercase();
        return if scheme == "http" || scheme == "https" { Target::Web(normalize_address(h)) } else { Target::Other { scheme, address: h.to_owned() } };
    }
    let base = normalize_address(base);
    let site = site_of(&base);
    if site.is_empty() {
        return Target::Other { scheme: String::new(), address: h.to_owned() };
    }
    let path_end = base.find(['?', '#']).unwrap_or(base.len());
    let joined = if h.starts_with('/') {
        format!("{site}{h}")
    } else if h.starts_with('?') {
        format!("{}{h}", &base[..path_end])
    } else if h.starts_with('#') {
        format!("{}{h}", &base[..base.find('#').unwrap_or(base.len())])
    } else {
        let path = &base[..path_end];
        let dir = &path[..path.rfind('/').map_or(path.len(), |i| i + 1)];
        format!("{dir}{h}")
    };
    Target::Web(normalize_address(&without_dots(&joined, &site)))
}

/// Takes out `.` and `..` from the path of a full address.
fn without_dots(address: &str, site: &str) -> String {
    let rest = &address[site.len()..];
    let tail_at = rest.find(['?', '#']).unwrap_or(rest.len());
    let (path, tail) = rest.split_at(tail_at);
    let mut out: Vec<&str> = Vec::new();
    let parts: Vec<&str> = path.split('/').skip(1).collect();
    for (i, seg) in parts.iter().enumerate() {
        match *seg {
            "." => {
                if i == parts.len() - 1 {
                    out.push("");
                }
            }
            ".." => {
                out.pop();
                if i == parts.len() - 1 {
                    out.push("");
                }
            }
            s => out.push(s),
        }
    }
    format!("{site}/{}{tail}", out.join("/"))
}

/// Whether an address names this computer or a private network (`localhost`, `127.0.0.1`, `10.x`,
/// `192.168.x`, `172.16-31.x`, `169.254.x`, `[::1]`, `*.local`, …). The browser never goes there for
/// a task: that is the person's own network, not the web.
pub fn is_private_address(url: &str) -> bool {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
    let host = if let Some(v6) = host_port.strip_prefix('[') {
        v6.split(']').next().unwrap_or("").to_ascii_lowercase()
    } else {
        host_port.split(':').next().unwrap_or("").to_ascii_lowercase()
    };
    let host = host.trim_end_matches('.');
    if host.is_empty() || host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") || host.ends_with(".internal") || !host.contains('.') && !host.contains(':') {
        return true;
    }
    if host.contains(':') {
        // IPv6: loopback, unspecified, unique-local (fc00::/7), link-local (fe80::/10), mapped IPv4.
        return host == "::1" || host == "::" || host.starts_with("fc") || host.starts_with("fd") || host.starts_with("fe8") || host.starts_with("fe9") || host.starts_with("fea") || host.starts_with("feb") || host.starts_with("::ffff:");
    }
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) {
        let n: Vec<u32> = parts.iter().map(|p| p.parse().unwrap_or(999)).collect();
        if n.iter().any(|&x| x > 255) {
            return true;
        }
        return matches!((n[0], n[1]), (0, _) | (10, _) | (127, _) | (169, 254) | (192, 168) | (100, 64..=127)) || (n[0] == 172 && (16..=31).contains(&n[1])) || n[0] >= 224;
    }
    false
}

/// Whether a text holds a placeholder that a privacy filter put in for a private detail, like
/// `[EMAIL_1]` or `[HIDDEN_2]`. It is never typed into a page or put in an address: it would mean
/// nothing there, and the real value stands behind it.
pub fn has_placeholder(text: &str) -> bool {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'[' {
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_uppercase() || b[j] == b'_') {
                j += 1;
            }
            let letters = j - i - 1;
            let digits_from = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if letters >= 3 && j > digits_from && j < b.len() && b[j] == b']' {
                return true;
            }
        }
        i += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_networks_are_not_the_web() {
        for u in ["http://localhost:3000", "https://127.0.0.1/", "http://10.0.0.5", "http://192.168.1.1/admin", "http://172.20.0.1", "http://[::1]/", "http://printer.local/", "http://intranet/"] {
            assert!(is_private_address(u), "{u}");
        }
        for u in ["https://shop.test/", "https://8.8.8.8/", "https://user@example.com/"] {
            assert!(!is_private_address(u), "{u}");
        }
    }

    #[test]
    fn links_are_read_against_the_page() {
        let base = "https://Shop.test/a/b/page?x=1#top";
        let web = |s: &str| Target::Web(s.to_owned());
        assert_eq!(resolve("/cart", base), web("https://shop.test/cart"));
        assert_eq!(resolve("?q=ink", base), web("https://shop.test/a/b/page?q=ink"));
        assert_eq!(resolve("#d=4111", base), web("https://shop.test/a/b/page?x=1#d=4111"));
        assert_eq!(resolve("next", base), web("https://shop.test/a/b/next"));
        assert_eq!(resolve("../../up", base), web("https://shop.test/up"));
        assert_eq!(resolve("//evil.test/x", base), web("https://evil.test/x"));
        assert_eq!(resolve("HTTPS://Evil.test", base), web("https://evil.test/"));
        assert_eq!(resolve("mailto:a@b.test", base), Target::Other { scheme: "mailto".into(), address: "mailto:a@b.test".into() });
        assert_eq!(resolve("JavaScript:void(0)", base), Target::Other { scheme: "javascript".into(), address: "JavaScript:void(0)".into() });
        assert_eq!(resolve("  ", base), Target::Nothing);
    }

    #[test]
    fn placeholders_are_found() {
        assert!(has_placeholder("send to [EMAIL_1] now"));
        assert!(!has_placeholder("[a1] or [AB1] or [EMAIL]"));
    }
}
