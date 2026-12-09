//! httpx's header list: ordered, case-insensitive, and with httpx's exact
//! merge rules, because the order and spelling of what is sent is part of
//! what a server sees.

/// What `httpx.AsyncClient()` sends before anything is configured (httpx
/// 0.28). `Accept-Encoding` is what httpx advertises WITHOUT the optional
/// `brotli` / `zstandard` packages -- neither is a dependency of sift-osint,
/// so that is what the Python engine sends.
pub const HTTPX_BASE_HEADERS: &[(&str, &str)] = &[
    ("Accept", "*/*"),
    ("Accept-Encoding", "gzip, deflate"),
    ("Connection", "keep-alive"),
    ("User-Agent", "python-httpx/0.28.1"),
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeaderList(Vec<(String, String)>);

impl HeaderList {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn from_pairs<K: Into<String>, V: Into<String>>(
        pairs: impl IntoIterator<Item = (K, V)>,
    ) -> Self {
        Self(
            pairs
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        )
    }

    /// httpx's client headers: the base set, updated with `configured`.
    pub fn httpx_client(configured: &[(String, String)]) -> Self {
        let mut headers = Self::from_pairs(HTTPX_BASE_HEADERS.iter().copied());
        headers.update(configured);
        headers
    }

    pub fn iter(&self) -> impl Iterator<Item = &(String, String)> {
        self.0.iter()
    }

    pub fn into_vec(self) -> Vec<(String, String)> {
        self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.0.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
    }

    /// The first value for `name`. (httpx joins repeats with ", "; nothing
    /// here reads a repeated header.)
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// `Headers.update`: every name in `other` is removed, then all of
    /// `other` is appended -- so an overridden header MOVES to the end and
    /// takes the new spelling.
    pub fn update(&mut self, other: &[(String, String)]) {
        for (name, _) in other {
            self.0.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
        }
        self.0.extend(other.iter().cloned());
    }

    /// `Headers.__setitem__`: replaces the first occurrence in place (new
    /// spelling, same position), drops any repeats, or appends.
    pub fn set(&mut self, name: &str, value: &str) {
        let mut found = false;
        self.0.retain_mut(|(k, v)| {
            if !k.eq_ignore_ascii_case(name) {
                return true;
            }
            if found {
                return false;
            }
            found = true;
            *k = name.to_string();
            *v = value.to_string();
            true
        });
        if !found {
            self.0.push((name.to_string(), value.to_string()));
        }
    }

    /// `Headers.setdefault`: append only if absent.
    pub fn set_default(&mut self, name: &str, value: &str) {
        if !self.contains(name) {
            self.0.push((name.to_string(), value.to_string()));
        }
    }

    /// `Headers.pop`: remove every occurrence.
    pub fn remove(&mut self, name: &str) {
        self.0.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
    }

    /// Put `prefix` in front, as httpx puts its auto headers (Host, a
    /// zero Content-Length) ahead of everything else.
    pub fn prepend(&mut self, prefix: Vec<(String, String)>) {
        let mut combined = prefix;
        combined.append(&mut self.0);
        self.0 = combined;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(list: &HeaderList) -> Vec<(&str, &str)> {
        list.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
    }

    #[test]
    fn update_moves_overridden_headers_to_the_end_in_the_new_spelling() {
        let mut list = HeaderList::httpx_client(&[
            ("User-Agent".into(), "UA".into()),
            ("accept".into(), "text/html".into()),
        ]);
        assert_eq!(
            pairs(&list),
            vec![
                ("Accept-Encoding", "gzip, deflate"),
                ("Connection", "keep-alive"),
                ("User-Agent", "UA"),
                ("accept", "text/html"),
            ]
        );
        list.update(&[("ACCEPT-ENCODING".into(), "identity".into())]);
        assert_eq!(pairs(&list)[3], ("ACCEPT-ENCODING", "identity"));
    }

    #[test]
    fn set_replaces_in_place_and_drops_repeats() {
        let mut list =
            HeaderList::from_pairs([("a", "1"), ("Host", "x"), ("b", "2"), ("host", "y")]);
        list.set("Host", "z");
        assert_eq!(pairs(&list), vec![("a", "1"), ("Host", "z"), ("b", "2")]);
        list.set("c", "3");
        assert_eq!(list.get("C"), Some("3"));
        list.set_default("c", "4");
        assert_eq!(list.get("c"), Some("3"));
        list.remove("HOST");
        assert!(!list.contains("host"));
    }
}
