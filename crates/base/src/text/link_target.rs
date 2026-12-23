//! What a link says about where it leads. The text of a link can name one place while the link opens
//! another, so a tooltip and a screen reader tell the real one.

use gpui::{SharedString, http_client::Url};

/// The most characters of a host. More of them would hide its end, which says whose it is.
const MAX_HOST: usize = 60;
/// The most characters of what follows the host.
const MAX_REST: usize = 120;

/// Where `url` leads, in the shortest form that's clear. A web address leaves out `https://`, a user name,
/// and a password. An address for mail is only that, unless the link names others who get the mail too. `None`
/// for a place in the document itself.
pub(super) fn link_target(url: &str) -> Option<SharedString> {
    Target::new(url).map(|target| target.shortened().into())
}

/// Whether `text`, the whole text of a link, already says where `url` leads.
pub(super) fn is_told_by(text: &str, url: &str) -> bool {
    let Some(target) = Target::new(url) else {
        return false;
    };
    let target = target.whole();
    let text = text.trim();
    // The reader sees a tab or a line break as a gap, where an address goes on without it.
    if text.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return false;
    }
    // No spelling of the address is longer, and reading a long text as one takes time.
    if text.len() > url.len() * 3 + "https://".len() {
        return false;
    }
    let bare = without_prefix(text, "https://").unwrap_or(text);
    let bare = without_prefix(bare, "mailto:").unwrap_or(bare);
    let bare = bare.strip_suffix('/').unwrap_or(bare);
    // A Markdown document makes `http://www.example.com` of `www.example.com`.
    let shown = match text.contains("://") {
        true => &target,
        false => target.strip_prefix("http://").unwrap_or(&target),
    };
    if bare.eq_ignore_ascii_case(shown) {
        return true;
    }
    // The same address in another spelling. One that isn't ASCII can look like another, and what comes before
    // an `@` isn't where a link leads.
    text.is_ascii()
        && !text.contains('@')
        && Target::new(text).is_some_and(|text| text.whole() == target)
}

fn without_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

struct Target {
    /// The scheme, when it isn't the usual one.
    scheme: &'static str,
    /// The host with its port, or nothing.
    host: String,
    rest: String,
}

impl Target {
    fn new(url: &str) -> Option<Self> {
        let url = url.trim();
        if url.is_empty() || url.starts_with('#') {
            return None;
        }
        let other = || Self {
            scheme: "",
            host: String::new(),
            rest: readable(url),
        };
        let Ok(parsed) = Url::parse(url) else {
            return Some(other());
        };
        let scheme = match parsed.scheme() {
            "https" => "",
            "http" => "http://",
            "mailto" => {
                let address = readable(parsed.path());
                let has_others = parsed.query_pairs().any(|(name, _)| {
                    ["to", "cc", "bcc"].contains(&name.to_ascii_lowercase().as_str())
                });
                return Some(match address.is_empty() || has_others {
                    true => other(),
                    false => Self {
                        rest: address,
                        ..other()
                    },
                });
            }
            _ => return Some(other()),
        };
        let Some(host) = parsed.host_str() else {
            return Some(other());
        };
        let host = match parsed.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_string(),
        };
        let mut rest = readable(parsed.path());
        if let Some(query) = parsed.query() {
            rest.push('?');
            rest.push_str(&readable(query));
        }
        if let Some(fragment) = parsed.fragment() {
            rest.push('#');
            rest.push_str(&readable(fragment));
        }
        if rest == "/" {
            rest.clear();
        }
        Some(Self { scheme, host, rest })
    }

    fn whole(&self) -> String {
        format!("{}{}{}", self.scheme, self.host, self.rest)
    }

    fn shortened(&self) -> String {
        let host = shortened(&self.host, 0, MAX_HOST);
        let rest = shortened(&self.rest, MAX_REST * 2 / 3, MAX_REST);
        format!("{}{host}{rest}", self.scheme)
    }
}

/// `text` in at most `max` characters, of which the first `head` are its first ones.
fn shortened(text: &str, head: usize, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let tail = max - head - 1;
    text.chars()
        .take(head)
        .chain(['…'])
        .chain(text.chars().skip(count - tail))
        .collect()
}

/// `text` with the letters of other scripts that a URL encodes, and with everything encoded that can't be
/// seen or that changes the order of what's around it.
fn readable(text: &str) -> String {
    let mut readable = String::with_capacity(text.len());
    let mut bytes = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some(byte) = encoded_byte(rest) {
            bytes.push(byte);
            rest = &rest[3..];
            continue;
        }
        push_decoded(&mut readable, &mut bytes);
        push_shown(&mut readable, c);
        rest = &rest[c.len_utf8()..];
    }
    push_decoded(&mut readable, &mut bytes);
    readable
}

/// The byte that the `%XX` at the start of `text` stands for.
fn encoded_byte(text: &str) -> Option<u8> {
    let digits = text.strip_prefix('%')?.get(..2)?;
    digits
        .bytes()
        .all(|digit| digit.is_ascii_hexdigit())
        .then(|| u8::from_str_radix(digits, 16).ok())?
}

/// Moves `bytes`, which were encoded, to the end of `text`. Only characters outside ASCII are decoded, since
/// the others may be encoded for their meaning in a URL.
fn push_decoded(text: &mut String, bytes: &mut Vec<u8>) {
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            match c.is_ascii() {
                true => push_encoded(text, c.encode_utf8(&mut [0; 4]).as_bytes()),
                false => push_shown(text, c),
            }
        }
        push_encoded(text, chunk.invalid());
    }
    bytes.clear();
}

fn push_shown(text: &mut String, c: char) {
    if is_unseen(c) {
        push_encoded(text, c.encode_utf8(&mut [0; 4]).as_bytes());
    } else {
        text.push(c);
    }
}

fn push_encoded(text: &mut String, bytes: &[u8]) {
    for byte in bytes {
        text.push_str(&format!("%{byte:02X}"));
    }
}

/// Characters that show nothing, or a space, or that change the order of the text around them.
fn is_unseen(c: char) -> bool {
    c.is_control()
        || c.is_whitespace()
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'..='\u{1160}'
                | '\u{17b4}'..='\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{e000}'..='\u{f8ff}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{ffff}'
                | '\u{e0000}'..='\u{10ffff}'
        )
}

#[cfg(test)]
mod tests {
    use super::{is_told_by, link_target};

    #[test]
    fn a_target_is_where_a_link_leads() {
        for (url, target) in [
            ("https://example.com", "example.com"),
            (
                "HTTPS://Example.com:443/Docs/?q=a%20b#top",
                "example.com/Docs/?q=a%20b#top",
            ),
            ("http://example.com:8080/", "http://example.com:8080"),
            ("https://shop.example@other.example/", "other.example"),
            ("https://shop.example:pass@other.example", "other.example"),
            (r"https:\\other.example\a", "other.example/a"),
            ("http://2130706433/", "http://127.0.0.1"),
            // A Cyrillic letter in the place of a Latin one.
            ("https://\u{430}pple.example", "xn--pple-43d.example"),
            (
                "https://ja.example/wiki/%E6%9D%B1%E4%BA%AC",
                "ja.example/wiki/東京",
            ),
            ("https://example.com/a%2Fb%zz%E6", "example.com/a%2Fb%zz%E6"),
            (
                "https://example.com/%E2%80%AEfdp.txt",
                "example.com/%E2%80%AEfdp.txt",
            ),
            ("mailto:ada@example.com?subject=Hello", "ada@example.com"),
            (
                "mailto:ada@example.com?BCC=bob@example.com",
                "mailto:ada@example.com?BCC=bob@example.com",
            ),
            ("file:///tmp/notes.txt", "file:///tmp/notes.txt"),
            ("src/main.rs:12", "src/main.rs:12"),
            ("a\u{202e}b\tc", "a%E2%80%AEb%09c"),
        ] {
            assert_eq!(link_target(url).as_deref(), Some(target), "{url}");
        }
        assert_eq!(link_target("#section"), None);
        assert_eq!(link_target(""), None);
    }

    /// The end of a host says whose it is, so a long one loses its start.
    #[test]
    fn a_long_target_keeps_whose_it_is() {
        let host = format!("shop.example.{}other.example", "a.".repeat(100));
        let target = link_target(&format!("https://{host}/{}", "path/".repeat(100))).unwrap();
        let (host, path) = target.split_once('/').unwrap();
        assert!(host.starts_with('…') && host.ends_with("a.other.example"));
        assert!(path.contains('…') && path.ends_with("path/"));
        assert_eq!(target.chars().count(), super::MAX_HOST + super::MAX_REST);
    }

    #[test]
    fn a_link_with_its_own_address_as_text_needs_no_more() {
        for (text, url) in [
            ("https://example.com", "https://example.com/"),
            ("example.com/docs", "https://example.com/docs"),
            ("Example.com", "https://example.com"),
            ("www.example.com", "http://www.example.com"),
            ("http://example.com/a", "http://example.com/a"),
            ("ada@example.com", "mailto:ada@example.com"),
            (
                "https://ja.example/wiki/%E6%9D%B1",
                "https://ja.example/wiki/%E6%9D%B1",
            ),
            (
                "https://ja.example/wiki/東",
                "https://ja.example/wiki/%E6%9D%B1",
            ),
            ("src/main.rs", "src/main.rs"),
        ] {
            assert!(is_told_by(text, url), "{text} {url}");
        }
        for (text, url) in [
            ("the docs", "https://example.com/docs"),
            ("https://shop.example", "https://other.example"),
            ("shop.example", "https://other.example/shop.example"),
            ("https://example.com", "http://example.com"),
            // The same text and address, which don't lead where they seem to.
            (
                "https://shop.example@other.example",
                "https://shop.example@other.example",
            ),
            ("\u{430}pple.example", "https://\u{430}pple.example"),
            ("shop.example\u{200b}", "https://shop.example"),
            (
                "https://shop.example\n.other.example",
                "https://shop.example.other.example",
            ),
            (
                "https://shop.example\t.other.example",
                "https://shop.example.other.example",
            ),
            (
                "ada@example.com",
                "mailto:ada@example.com?to=bob@other.example",
            ),
            ("", "https://example.com"),
            ("Section", "#section"),
        ] {
            assert!(!is_told_by(text, url), "{text} {url}");
        }
    }
}
