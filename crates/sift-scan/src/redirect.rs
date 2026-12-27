//! What a redirect says about an account.
//!
//! The engines follow redirects, so the status a rule is checked against is
//! the LAST page's. Two kinds of answer are lost that way, and both are put
//! right here rather than in [`sift_core::detection`], which stays a pure
//! function of one status and one body:
//!
//! * **A rule that expects a redirect.** Many sites answer a missing account
//!   with a 301 or 302 to some other page, and their rule says so. The page
//!   that follows is a 200 without the hit marker, which reads as unclear.
//! * **A hit read off the home page.** A site that sends a missing account to
//!   its home page can match a loose hit marker there, which reads as found.
//!
//! What decides is the hop where the username left the address. A redirect
//! that keeps it (http to https, a trailing slash, the canonical spelling) is
//! still about the same account and says nothing about whether it exists.

use sift_core::detection::{QueryConfidence, Rule, Verdict, evaluate};
use url::Url;

use crate::fetch::Resp;

/// Stored with a hit that was read off the site's home page.
pub const HOME_PAGE_REASON: &str =
    "redirected to the site's home page, so what it shows is not the account's page";

/// Pages a site shows to a visitor it wants something from first. Landing on
/// one says nothing about the account.
const GATES: [&str; 13] = [
    "login",
    "logon",
    "signin",
    "signup",
    "register",
    "captcha",
    "challenge",
    "consent",
    "verify",
    "blocked",
    "denied",
    "checkpoint",
    "maintenance",
];

/// The same, for words too short to look for inside another one ("author").
const GATE_NAMES: [&str; 5] = ["auth", "oauth", "sso", "cdncgi", "accounts"];

/// Evaluate a rule against a response, the redirects on the way included.
pub fn judge(rule: &Rule, response: &Resp, site_username: &str) -> Verdict {
    let seen = evaluate(rule, Some(i64::from(response.status)), Some(&response.text));
    let Some(left) = Departure::of(response, site_username) else {
        return seen;
    };
    if seen.exists == Some(true) {
        if left.reached_home_page() {
            return Verdict {
                exists: None,
                confidence: QueryConfidence::Ambiguous,
                reason: HOME_PAGE_REASON.to_owned(),
            };
        }
        return seen;
    }
    // A block page or a server error behind the redirect leaves the question
    // open, as it does without one.
    if seen.is_decided()
        || !(200..300).contains(&response.status)
        || !left.stayed_on_site()
        || left.met_a_gate()
    {
        return seen;
    }
    let code = Some(i64::from(left.code));
    let exists = if rule.missing.code == code && rule.exists.code != code {
        false
    } else if rule.exists.code == code
        && rule.missing.code != code
        && !left.reached_home_page()
        && left.shows(&rule.exists.string, &response.text)
    {
        // The few sites that send a username on to the account's numbered
        // page, and answer 404 for one that is not taken.
        true
    } else {
        return seen;
    };
    Verdict {
        exists: Some(exists),
        confidence: QueryConfidence::Probable,
        reason: format!(
            "status {} matched on the redirect away from the username's address",
            left.code
        ),
    }
}

/// The hop at which the username left the address, for good.
struct Departure {
    /// The status the site answered the username's own address with.
    code: u16,
    from: Url,
    /// Every address after it, the final one last.
    after: Vec<Url>,
}

impl Departure {
    /// `None` when nothing was redirected, when the final address still names
    /// the account, or when none ever did (a POST with the name in its body).
    fn of(response: &Resp, site_username: &str) -> Option<Self> {
        let wanted = site_username.to_lowercase();
        if wanted.is_empty() || names(&response.url, &wanted) {
            return None;
        }
        let last = response
            .redirects
            .iter()
            .rposition(|(_, url)| names(url, &wanted))?;
        let (code, from) = &response.redirects[last];
        let after = response.redirects[last + 1..]
            .iter()
            .map(|(_, url)| url)
            .chain([&response.url])
            .map(|url| Url::parse(url).ok())
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            code: *code,
            from: Url::parse(from).ok()?,
            after,
        })
    }

    /// The final page is the root of the same host, or of the one above it
    /// (`name.site.com` to `site.com`). Another site's root does not count:
    /// people point their page at a domain of their own.
    fn reached_home_page(&self) -> bool {
        let Some(end) = self.after.last() else {
            return false;
        };
        let (from, to) = (host(&self.from), host(end));
        end.path() == "/" && (from == to || is_under(&from, &to))
    }

    fn stayed_on_site(&self) -> bool {
        let from = host(&self.from);
        self.after.iter().all(|url| {
            let to = host(url);
            from == to || is_under(&from, &to) || is_under(&to, &from)
        })
    }

    fn met_a_gate(&self) -> bool {
        self.after.iter().any(|url| {
            let host = host(url);
            url.path().split('/').chain(host.split('.')).any(|part| {
                let word: String = part
                    .chars()
                    .filter(char::is_ascii_alphanumeric)
                    .map(|c| c.to_ascii_lowercase())
                    .collect();
                GATE_NAMES.contains(&word.as_str()) || GATES.iter().any(|g| word.contains(g))
            })
        })
    }

    /// Whether the hit marker is on the page or in an address on the way
    /// (a rule for a redirect describes where it leads). True without one.
    fn shows(&self, marker: &str, text: &str) -> bool {
        text.contains(marker) || self.after.iter().any(|url| url.as_str().contains(marker))
    }
}

fn host(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    host.strip_prefix("www.").unwrap_or(host).to_owned()
}

/// `a.site.com` is under `site.com`. A bare suffix (`com`) is no site.
fn is_under(host: &str, parent: &str) -> bool {
    parent.contains('.')
        && host
            .strip_suffix(parent)
            .is_some_and(|rest| rest.ends_with('.'))
}

/// Whether an address names the account, however it is spelled or escaped.
fn names(url: &str, lower_username: &str) -> bool {
    let url = unescape(url).to_lowercase();
    url.contains(lower_username) || url.replace('+', " ").contains(lower_username)
}

fn unescape(url: &str) -> String {
    let bytes = url.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |at: usize| {
            bytes
                .get(at)
                .and_then(|b| char::from(*b).to_digit(16))
                .and_then(|d| u8::try_from(d).ok())
        };
        if bytes[i] == b'%'
            && let (Some(high), Some(low)) = (hex(i + 1), hex(i + 2))
        {
            out.push(high * 16 + low);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sift_core::detection::RuleSide;

    fn rule(exists: (i64, &str), missing: (i64, &str)) -> Rule {
        let side = |(code, string): (i64, &str)| RuleSide {
            code: Some(code),
            string: string.to_owned(),
        };
        Rule {
            exists: side(exists),
            missing: side(missing),
        }
    }

    /// A rule whose missing side is a redirect.
    fn missing_302() -> Rule {
        rule((200, "PROFILE_MARKER"), (302, ""))
    }

    fn resp(hops: &[(u16, &str)], url: &str, status: u16, text: &str) -> Resp {
        Resp {
            status,
            text: text.to_owned(),
            url: url.to_owned(),
            redirects: hops.iter().map(|(s, u)| (*s, (*u).to_owned())).collect(),
            ..Resp::default()
        }
    }

    fn exists(rule: &Rule, response: &Resp, username: &str) -> Option<bool> {
        judge(rule, response, username).exists
    }

    #[test]
    fn a_missing_code_that_is_a_redirect_is_read_off_the_redirect() {
        let page = resp(
            &[(302, "https://site.test/users/nobody")],
            "https://site.test/",
            200,
            "<html>welcome</html>",
        );
        let verdict = judge(&missing_302(), &page, "nobody");
        assert_eq!(verdict.exists, Some(false));
        assert_eq!(verdict.confidence, QueryConfidence::Probable);
        // What the status alone says, and what was stored before.
        assert_eq!(
            evaluate(&missing_302(), Some(200), Some(&page.text)).exists,
            None
        );
    }

    #[test]
    fn a_redirect_that_keeps_the_username_says_nothing() {
        for (from, to) in [
            ("http://site.test/nobody", "https://site.test/nobody"),
            ("https://site.test/NoBody", "https://site.test/nobody/"),
            (
                "https://site.test/no%20body",
                "https://site.test/?q=no+body",
            ),
        ] {
            let name = if from.contains("%20") {
                "no body"
            } else {
                "nobody"
            };
            let page = resp(&[(302, from)], to, 200, "<html></html>");
            assert_eq!(exists(&missing_302(), &page, name), None, "{from}");
        }
    }

    #[test]
    fn only_the_hop_that_drops_the_username_counts() {
        let hops = [
            (301, "http://site.test/nobody"),
            (302, "https://site.test/nobody"),
        ];
        let page = resp(&hops, "https://site.test/explore", 200, "<html></html>");
        assert_eq!(exists(&missing_302(), &page, "nobody"), Some(false));
        let missing_301 = rule((200, "PROFILE_MARKER"), (301, ""));
        assert_eq!(exists(&missing_301, &page, "nobody"), None);
    }

    #[test]
    fn a_login_or_check_page_is_not_an_answer() {
        for to in [
            "https://site.test/login",
            "https://site.test/users/sign_in",
            "https://site.test/account/SignUp.php",
            "https://login.site.test/",
            "https://site.test/cdn-cgi/l/chk",
            "https://site.test/captcha-check",
            "https://elsewhere.test/",
        ] {
            let page = resp(&[(302, "https://site.test/nobody")], to, 200, "x");
            assert_eq!(exists(&missing_302(), &page, "nobody"), None, "{to}");
        }
        // Passed through on the way, too.
        let hops = [
            (302, "https://site.test/nobody"),
            (302, "https://site.test/login"),
        ];
        let page = resp(&hops, "https://site.test/", 200, "x");
        assert_eq!(exists(&missing_302(), &page, "nobody"), None);
        // "auth" is a word of its own, not the start of "authors".
        let page = resp(&hops[..1], "https://site.test/authors", 200, "x");
        assert_eq!(exists(&missing_302(), &page, "nobody"), Some(false));
    }

    #[test]
    fn a_blocked_page_behind_the_redirect_stays_open() {
        let page = resp(
            &[(302, "https://site.test/nobody")],
            "https://site.test/",
            403,
            "denied",
        );
        assert_eq!(exists(&missing_302(), &page, "nobody"), None);
    }

    #[test]
    fn a_hit_on_the_home_page_is_not_a_hit() {
        // Seen on a news site: the rule looks for "summary", and the home
        // page has "summary_large_image" in its head.
        let loose = rule((200, "summary"), (404, "Not found"));
        let head = "<meta name=\"twitter:card\" content=\"summary_large_image\">";
        for (from, to) in [
            (
                "https://www.site.test/author/nobody/",
                "https://www.site.test/",
            ),
            ("https://site.test/author/nobody/", "https://www.site.test"),
            ("https://nobody.site.test/", "https://www.site.test/?r=1"),
        ] {
            let page = resp(&[(301, from)], to, 200, head);
            let verdict = judge(&loose, &page, "nobody");
            assert_eq!(verdict.exists, None, "{from}");
            assert_eq!(verdict.reason, HOME_PAGE_REASON);
        }
    }

    #[test]
    fn real_hits_behind_a_redirect_survive() {
        let loose = rule((200, "summary"), (404, "Not found"));
        for (from, to) in [
            // A numbered page, a page on the person's own domain, their own
            // subdomain, and no redirect at all.
            ("https://site.test/u/somebody", "https://site.test/u/123"),
            ("https://somebody.site.test/", "https://their-own.test/"),
            ("https://site.test/@somebody", "https://somebody.site.test/"),
        ] {
            let page = resp(&[(301, from)], to, 200, "summary");
            assert_eq!(exists(&loose, &page, "somebody"), Some(true), "{from}");
        }
        let page = resp(&[], "https://site.test/", 200, "summary");
        assert_eq!(exists(&loose, &page, "somebody"), Some(true));
    }

    #[test]
    fn a_hit_code_that_is_a_redirect_is_read_off_the_redirect() {
        let numbered = rule((302, ""), (404, "User not found"));
        let hop = [(302, "https://site.test/users/somebody")];
        let page = resp(&hop, "https://site.test/users/123", 200, "<html></html>");
        assert_eq!(exists(&numbered, &page, "somebody"), Some(true));
        for to in ["https://site.test/", "https://site.test/login"] {
            let page = resp(&hop, to, 200, "<html></html>");
            assert_eq!(exists(&numbered, &page, "somebody"), None, "{to}");
        }
        // With a marker, it has to show up on the page or in the address.
        let marked = rule((302, "/users/"), (404, ""));
        let page = resp(&hop, "https://site.test/users/123", 200, "x");
        assert_eq!(exists(&marked, &page, "somebody"), Some(true));
        let page = resp(&hop, "https://site.test/other", 200, "x");
        assert_eq!(exists(&marked, &page, "somebody"), None);
    }

    #[test]
    fn a_response_without_addresses_is_judged_as_before() {
        let page = resp(&[], "", 200, "PROFILE_MARKER");
        assert_eq!(exists(&missing_302(), &page, "somebody"), Some(true));
        let page = resp(&[], "", 200, "nothing");
        assert_eq!(exists(&missing_302(), &page, "somebody"), None);
    }
}
