//! Addresses: which ones the browser may open at all.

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
    fn placeholders_are_found() {
        assert!(has_placeholder("send to [EMAIL_1] now"));
        assert!(!has_placeholder("[a1] or [AB1] or [EMAIL]"));
    }
}
