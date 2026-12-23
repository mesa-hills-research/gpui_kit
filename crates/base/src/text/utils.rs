use std::sync::Arc;

use data_url::DataUrl;
use gpui::{Image, ImageFormat};

const NUMBERED_PREFIXES_1: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const NUMBERED_PREFIXES_2: &str = "abcdefghijklmnopqrstuvwxyz";

const BULLETS: [&str; 5] = ["•", "◦", "▪", "‣", "⁃"];

/// Returns an ordered-list item's ordinal, defaulting omitted starts to one.
pub(super) fn ordered_list_ordinal(start: Option<u32>, ix: usize) -> u32 {
    start
        .unwrap_or(1)
        .saturating_add(u32::try_from(ix).unwrap_or(u32::MAX))
}

/// Whether a list's markers are numbers. A nested ordered list is lettered
/// unless it starts at zero.
pub(super) fn list_shows_numbers(ordered: bool, start: Option<u32>, depth: usize) -> bool {
    ordered && (depth == 0 || start == Some(0))
}

/// Two-digit markers of one digit twice. Whichever digit is widest in a
/// font, the widest two-digit number is among them.
pub(super) const TWO_DIGIT_MARKERS: [&str; 10] = [
    "00. ", "11. ", "22. ", "33. ", "44. ", "55. ", "66. ", "77. ", "88. ", "99. ",
];

/// Returns the prefix for a list item.
pub(super) fn list_item_prefix(
    ix: usize,
    start: Option<u32>,
    ordered: bool,
    depth: usize,
) -> String {
    if ordered {
        let ordinal = ordered_list_ordinal(start, ix);
        if list_shows_numbers(ordered, start, depth) {
            return format!("{ordinal}. ");
        }

        let alpha_ix = ordinal.saturating_sub(1) as usize;
        if depth == 1 {
            return format!(
                "{}. ",
                NUMBERED_PREFIXES_1
                    .chars()
                    .nth(alpha_ix % NUMBERED_PREFIXES_1.len())
                    .unwrap()
            );
        } else {
            return format!(
                "{}. ",
                NUMBERED_PREFIXES_2
                    .chars()
                    .nth(alpha_ix % NUMBERED_PREFIXES_2.len())
                    .unwrap()
            );
        }
    } else {
        let depth = depth.min(BULLETS.len() - 1);
        let bullet = BULLETS[depth];
        return format!("{} ", bullet);
    }
}

/// Decodes a `data:` URL whose mime type names an image format GPUI can
/// decode. Anything else (another scheme, a non-image body, malformed
/// base64, an SVG that names a file) yields `None`, and the caller keeps the
/// URL URI-backed so GPUI's own loader reports the failure.
pub(super) fn data_url_image(url: &str) -> Option<Arc<Image>> {
    let data_url = DataUrl::process(url).ok()?;
    let mime = data_url.mime_type();
    let format = ImageFormat::from_mime_type(&format!("{}/{}", mime.type_, mime.subtype))?;
    let (bytes, _fragment) = data_url.decode_to_vec().ok()?;
    if format == ImageFormat::Svg && !is_self_contained(&bytes) {
        return None;
    }
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

/// Whether an SVG draws without any other file. An `<image>` in it can name one.
///
/// It refuses what it can't be sure of, such as a compressed SVG or one that declares entities, because
/// an entity can stand for a name.
fn is_self_contained(svg: &[u8]) -> bool {
    let Ok(svg) = std::str::from_utf8(svg) else {
        return false;
    };
    let svg = svg.to_ascii_lowercase();
    if svg.contains("<!doctype") || svg.contains("<!entity") {
        return false;
    }
    // Every `<` counts, also one in a comment, so nothing depends on finding where a comment ends.
    svg.match_indices('<')
        .all(|(at, _)| tag_is_self_contained(&svg[at + 1..]))
}

/// The same for one tag, whose text begins at its name.
fn tag_is_self_contained(tag: &str) -> bool {
    let is_name = |c: char| !c.is_whitespace() && !matches!(c, '/' | '>' | '=' | '"' | '\'');
    let split = |text: &str| text.find(|c| !is_name(c)).unwrap_or(text.len());
    let local = |name: &str| name.rsplit(':').next().unwrap_or_default().to_owned();

    let (name, mut rest) = tag.split_at(split(tag));
    if !matches!(local(name).as_str(), "image" | "feimage") {
        return true;
    }
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.starts_with('>') {
            return true;
        }
        let (name, value) = rest.split_at(split(rest));
        let Some(value) = value.trim_start().strip_prefix('=').map(str::trim_start) else {
            return false;
        };
        let Some(quote) = value.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            return false;
        };
        let Some((value, after)) = value[1..].split_once(quote) else {
            return false;
        };
        // The renderer takes a `data:` URL that it can't read for the name of a file. XML has made spaces of
        // the line breaks and tabs by then, which a URL may have anywhere.
        let value = value.replace(['\t', '\n', '\r'], " ");
        if local(name) == "href" && DataUrl::process(&value).is_err() {
            return false;
        }
        rest = after;
    }
}

#[cfg(test)]
mod tests {
    use gpui::ImageFormat;

    use crate::text::utils::{data_url_image, is_self_contained, list_item_prefix};

    #[test]
    fn test_data_url_image() {
        fn image(url: &str) -> (ImageFormat, Vec<u8>) {
            let image = data_url_image(url)
                .unwrap_or_else(|| panic!("expected an embedded image for {url:?}"));
            (image.format(), image.bytes().to_vec())
        }

        assert_eq!(
            image("data:image/png;base64,iVBORw0KGgo="),
            (ImageFormat::Png, b"\x89PNG\r\n\x1a\n".to_vec())
        );
        // Legacy mime aliases and the percent-encoded (non-base64) body form.
        assert_eq!(
            image("data:image/jpg;base64,/9j/4A=="),
            (ImageFormat::Jpeg, b"\xff\xd8\xff\xe0".to_vec())
        );
        assert_eq!(
            image("data:image/svg+xml,%3Csvg%3E%3C/svg%3E"),
            (ImageFormat::Svg, b"<svg></svg>".to_vec())
        );

        assert!(data_url_image("https://example.com/logo.png").is_none());
        assert!(data_url_image("data:text/plain;base64,aGVsbG8=").is_none());
        assert!(data_url_image("data:image/png;base64,not*base64").is_none());
        assert!(data_url_image("data:image/png").is_none());
    }

    #[test]
    fn an_svg_draws_without_files() {
        for svg in [
            "<svg><image href='/tmp/x.png'/></svg>",
            "<svg><image xlink:href=\"file:///x.png\"/></svg>",
            "<svg><image href = '//example.com/a.png'></image></svg>",
            "<svg><s:image a='>' x:HREF='\\\\host\\a.png'/></svg>",
            "<svg><image\n\thref='&#47;x'/></svg>",
            "<svg><image href='data:,x' xlink:href='/x'/></svg>",
            "<svg><filter><feImage href='/x'/></filter></svg>",
            "<svg><image href=/x></svg>",
            "<svg><image href='data:/../../x.png'/></svg>",
            "<svg><image href='data:x&#44;'/></svg>",
            "<svg><image href='da\nta:,/../../x.png'/></svg>",
            "<svg><image href='d\tata:,x'/></svg>",
            "<svg><image href='/x",
            "<!DOCTYPE svg [<!ENTITY a '/x'>]><svg><image href='&a;'/></svg>",
            "<svg><!-- --><image href='/x'/><!-- --></svg>",
        ] {
            assert!(!is_self_contained(svg.as_bytes()), "{svg}");
        }
        // A compressed one.
        assert!(!is_self_contained(&[0x1f, 0x8b, 8, 0]));
        for svg in [
            "<svg></svg>",
            "<svg><image href='data:image/png;base64,AA=='/></svg>",
            "<svg><use href='#a'/><a href='https://example.com'><text>images</text></a></svg>",
            "<svg><image x='1' y=\"2\" /></svg>",
        ] {
            assert!(is_self_contained(svg.as_bytes()), "{svg}");
        }
    }

    #[test]
    fn test_list_item_prefix() {
        assert_eq!(list_item_prefix(0, Some(1), true, 0), "1. ");
        assert_eq!(list_item_prefix(1, Some(1), true, 0), "2. ");
        assert_eq!(list_item_prefix(2, Some(1), true, 0), "3. ");
        assert_eq!(list_item_prefix(10, Some(1), true, 0), "11. ");
        assert_eq!(list_item_prefix(0, Some(3), true, 0), "3. ");
        assert_eq!(list_item_prefix(1, Some(3), true, 0), "4. ");
        assert_eq!(list_item_prefix(0, Some(1), true, 1), "A. ");
        assert_eq!(list_item_prefix(1, Some(1), true, 1), "B. ");
        assert_eq!(list_item_prefix(0, Some(4), true, 1), "D. ");
        assert_eq!(list_item_prefix(1, Some(4), true, 1), "E. ");
        assert_eq!(list_item_prefix(0, Some(1), true, 2), "a. ");
        assert_eq!(list_item_prefix(1, Some(1), true, 2), "b. ");
        assert_eq!(list_item_prefix(6, Some(1), true, 2), "g. ");
        assert_eq!(list_item_prefix(0, Some(0), true, 1), "0. ");
        assert_eq!(list_item_prefix(1, Some(0), true, 1), "1. ");
        assert_eq!(list_item_prefix(0, None, false, 0), "• ");
        assert_eq!(list_item_prefix(0, None, false, 1), "◦ ");
        assert_eq!(list_item_prefix(0, None, false, 2), "▪ ");
        assert_eq!(list_item_prefix(0, None, false, 3), "‣ ");
        assert_eq!(list_item_prefix(0, None, false, 4), "⁃ ");
    }
}
