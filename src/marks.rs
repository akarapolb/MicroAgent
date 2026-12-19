//! Addresses: how they are compared, and where each one was seen.

use crate::gate::Origin;

/// An address as it is compared: the scheme and host in lower case, and a `/` when there is no
/// path. Everything after the host is kept as it is, the part after `#` included, because a page
/// can read it. As a browser reads a web address, a user name before `@` is not part of the host
/// (`https://shop.test@evil.test` is `evil.test`), and a `\` in its path is a `/`.
pub fn normalize_address(address: &str) -> String {
    let a = address.trim();
    let Some(colon) = a.find("://") else {
        return a.to_owned();
    };
    let scheme = a[..colon].to_lowercase();
    let web = matches!(scheme.as_str(), "http" | "https" | "ws" | "wss" | "ftp");
    let rest = &a[colon + 3..];
    let stops: &[char] = if web { &['/', '?', '#', '\\'] } else { &['/', '?', '#'] };
    let end = rest.find(stops).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(end);
    let host = if web { host.rsplit('@').next().unwrap_or(host) } else { host };
    let mut tail = tail.to_owned();
    if web {
        let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
        tail = format!("{}{}", tail[..path_end].replace('\\', "/"), &tail[path_end..]);
    }
    let tail = if tail.is_empty() || !tail.starts_with('/') { format!("/{tail}") } else { tail };
    format!("{scheme}://{}{tail}", host.to_lowercase())
}

/// The site of an address: its scheme, host and port, such as `https://shop.test`. Empty when it is
/// not an address.
pub fn site_of(address: &str) -> String {
    let a = normalize_address(address);
    let Some(colon) = a.find("://") else {
        return String::new();
    };
    let rest = &a[colon + 3..];
    let end = rest.find('/').unwrap_or(rest.len());
    if end == 0 {
        return String::new();
    }
    a[..colon + 3 + end].to_owned()
}

/// The web addresses in a text, such as the person's message.
pub(crate) fn addresses_in(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '(' | ')' | '[' | ']')) {
        let lower = word.to_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            let w = word.trim_end_matches(['.', ',', ';', ':', '!', '?']);
            if !site_of(w).is_empty() {
                out.push(normalize_address(w));
            }
        }
    }
    out
}

/// Every address the task has met, and where.
#[derive(Clone, Debug, Default)]
pub(crate) struct Seen {
    /// The address, and the site of the page it was seen on (`None`: given by the person or a search).
    list: Vec<(String, Option<String>)>,
}

impl Seen {
    pub(crate) fn give(&mut self, address: &str) {
        self.add(normalize_address(address), None);
    }

    pub(crate) fn saw_at(&mut self, address: &str, site: &str) {
        self.add(normalize_address(address), Some(site.to_owned()));
    }

    fn add(&mut self, address: String, at: Option<String>) {
        if !self.list.iter().any(|(a, s)| *a == address && *s == at) {
            self.list.push((address, at));
        }
    }

    /// Where `address` came from, for opening it on `place` (the site it leads to).
    pub(crate) fn origin(&self, address: &str, place: &str) -> Origin {
        let address = normalize_address(address);
        let at: Vec<&Option<String>> = self.list.iter().filter(|(a, _)| *a == address).map(|(_, s)| s).collect();
        if at.iter().any(|s| s.is_none()) {
            Origin::Given
        } else if at.iter().any(|s| s.as_deref() == Some(place)) {
            Origin::SeenHere
        } else if !at.is_empty() {
            Origin::SeenElsewhere
        } else {
            Origin::Unknown
        }
    }

    /// Every address met, wherever it was.
    pub(crate) fn all(&self) -> impl Iterator<Item = &str> {
        self.list.iter().map(|(a, _)| a.as_str())
    }

    pub(crate) fn to_json(&self) -> serde_json::Value {
        serde_json::Value::Array(self.list.iter().map(|(a, s)| serde_json::json!([a, s])).collect())
    }

    pub(crate) fn from_json(v: &serde_json::Value) -> Seen {
        let mut seen = Seen::default();
        for e in v.as_array().into_iter().flatten() {
            match e[1].as_str() {
                Some(site) => seen.saw_at(e[0].as_str().unwrap_or(""), site),
                None => seen.give(e[0].as_str().unwrap_or("")),
            }
        }
        seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_compare_in_full() {
        assert_eq!(normalize_address("HTTPS://Shop.Test"), "https://shop.test/");
        assert_eq!(normalize_address("https://shop.test/Cart?A=1#Top"), "https://shop.test/Cart?A=1#Top");
        assert_eq!(normalize_address("https://shop.test?q=1"), "https://shop.test/?q=1");
        assert_ne!(normalize_address("https://shop.test/a#x"), normalize_address("https://shop.test/a#y"), "the part after # can carry data");
        assert_eq!(site_of("https://Shop.test:8443/a/b"), "https://shop.test:8443");
        assert_eq!(site_of("http://shop.test/"), "http://shop.test");
        assert_ne!(site_of("http://shop.test"), site_of("https://shop.test"), "a site is an exact origin");
        assert_eq!(site_of("not an address"), "");
    }

    #[test]
    fn addresses_are_found_in_words() {
        let found = addresses_in("Buy ink at https://Shop.test/ink, or (https://other.test). Not ftp://x or www.y.test.");
        assert_eq!(found, vec!["https://shop.test/ink", "https://other.test/"]);
    }

    #[test]
    fn each_address_remembers_where_it_came_from() {
        let mut s = Seen::default();
        s.give("https://shop.test");
        s.saw_at("https://shop.test/ink", "https://shop.test");
        s.saw_at("https://evil.test/x", "https://shop.test");
        assert_eq!(s.origin("https://SHOP.test/", "https://shop.test"), Origin::Given);
        assert_eq!(s.origin("https://shop.test/ink", "https://shop.test"), Origin::SeenHere);
        assert_eq!(s.origin("https://evil.test/x", "https://evil.test"), Origin::SeenElsewhere);
        assert_eq!(s.origin("https://shop.test/ink#4111", "https://shop.test"), Origin::Unknown);
    }
}
