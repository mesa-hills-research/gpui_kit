/// Whether people write a comma before the fraction in `locale`, such as `de` or `pt-BR`. The data is
/// from Unicode's CLDR.
pub(super) fn has_decimal_comma(locale: &str) -> bool {
    let mut parts = locale.split(['-', '_']);
    let language = parts.next().unwrap_or_default().to_ascii_lowercase();
    // A script such as `Latn` can come before the region.
    let region = parts
        .find(|part| part.len() == 2 || part.bytes().all(|byte| byte.is_ascii_digit()))
        .map(|region| region.to_ascii_uppercase());
    match (language.as_str(), region.as_deref()) {
        ("de", region) => !matches!(region, Some("CH" | "LI")),
        ("it", region) => region != Some("CH"),
        ("es", region) => matches!(
            region,
            None | Some("ES" | "AR" | "BO" | "CL" | "CO" | "CR" | "EC" | "GQ" | "PY" | "UY" | "VE")
        ),
        (language, _) => matches!(
            language,
            "af" | "az"
                | "be"
                | "bg"
                | "bs"
                | "ca"
                | "cs"
                | "da"
                | "el"
                | "et"
                | "eu"
                | "fi"
                | "fo"
                | "fr"
                | "gl"
                | "hr"
                | "hu"
                | "hy"
                | "id"
                | "is"
                | "ka"
                | "kk"
                | "ky"
                | "lb"
                | "lt"
                | "lv"
                | "mk"
                | "nb"
                | "nl"
                | "nn"
                | "no"
                | "pl"
                | "pt"
                | "ro"
                | "ru"
                | "sk"
                | "sl"
                | "sq"
                | "sr"
                | "sv"
                | "tr"
                | "uk"
                | "uz"
                | "vi"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::has_decimal_comma;

    #[test]
    fn goes_by_the_language_and_the_region() {
        for locale in ["de", "it", "fr-CA", "pt_BR", "es-AR", "sr-Latn-RS", "DE-at"] {
            assert!(has_decimal_comma(locale), "{locale}");
        }
        for locale in ["en", "zh-CN", "ja", "de-CH", "es-MX", "es-419", ""] {
            assert!(!has_decimal_comma(locale), "{locale}");
        }
    }
}
