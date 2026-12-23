use gpui::App;

/// Opens the address of a link in the system's browser, or a new message for a `mailto` one. Returns whether
/// it did.
///
/// Only `http`, `https`, and `mailto` addresses open. Handle any other one yourself.
pub fn open_link(url: &str, cx: &mut App) -> bool {
    let opens = opens_by_itself(url);
    if opens {
        cx.open_url(&encoded(url));
    }
    opens
}

/// `url` with the characters encoded that a URL can't have, as browsers do.
fn encoded(url: &str) -> String {
    url.chars()
        .fold(String::with_capacity(url.len()), |mut encoded, c| {
            if c.is_whitespace()
                || matches!(c, '"' | '<' | '>' | '`' | '\\' | '^' | '{' | '|' | '}')
            {
                let mut bytes = [0; 4];
                for byte in c.encode_utf8(&mut bytes).bytes() {
                    encoded.push_str(&format!("%{byte:02X}"));
                }
            } else {
                encoded.push(c);
            }
            encoded
        })
}

/// Whether a click opens `url` when the application has no say in it.
fn opens_by_itself(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    let is_web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
    let is_known = is_web && rest.starts_with("//") || scheme.eq_ignore_ascii_case("mailto");
    is_known && !url.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_pages_and_messages_open() {
        for url in [
            "https://example.com",
            "HTTP://example.com/a?b",
            "mailto:ada@example.com",
        ] {
            assert!(opens_by_itself(url), "{url}");
        }
        for url in [
            "",
            "example.com",
            "/tmp/notes.txt",
            "https:example.com",
            "file:///tmp/notes.txt",
            "vscode://file/tmp/x",
            "https://example.com\na",
        ] {
            assert!(!opens_by_itself(url), "{url:?}");
        }
        assert_eq!(
            encoded("https://example.com/a b\""),
            "https://example.com/a%20b%22"
        );
    }
}
