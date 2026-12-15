//! The `role(...)` parser maps names like `"list_box_option"` to
//! [`gpui::Role::ListBoxOption`]. The macro generates the parser and the name
//! list for [`crate::typings`] from the same variants. Every declared name
//! must parse at runtime.
//!
//! Listing `accesskit` variants explicitly catches renames at compile time.
//! Deriving the list at runtime would require `accesskit`'s `enumn` feature,
//! currently enabled only through a Linux dependency.
//!
//! Omit `Role::GenericContainer`. GPUI filters it from the accessibility tree
//! and rejects it in debug assertions.

/// Report this filtered role separately from an unknown role.
pub const FILTERED_ROLE: &str = "generic_container";

macro_rules! roles {
    ($($variant:ident),+ $(,)?) => {
        /// Returns the snake_case role names in `accesskit` declaration order.
        pub fn role_names() -> Vec<String> {
            vec![$(snake_case(stringify!($variant))),+]
        }

        /// Returns the matching role. Rejects ASCII uppercase letters and
        /// returns `None` if the converted name matches no variant.
        pub fn role_from_name(name: &str) -> Option<gpui::Role> {
            if name.chars().any(|character| character.is_ascii_uppercase()) {
                return None;
            }
            match pascal_case(name).as_str() {
                $(stringify!($variant) => Some(gpui::Role::$variant),)+
                _ => None,
            }
        }
    };
}

// Keep the list compact so it's easy to compare with `accesskit`.
#[rustfmt::skip]
roles!(
    Unknown, TextRun, Cell, Label, Image, Link, Row, ListItem, ListMarker, TreeItem, ListBoxOption,
    MenuItem, MenuListOption, Paragraph, CheckBox, RadioButton, TextInput, Button, DefaultButton,
    Pane, RowHeader, ColumnHeader, RowGroup, List, Table, LayoutTableCell, LayoutTableRow,
    LayoutTable, Switch, Menu, MultilineTextInput, SearchInput, DateInput, DateTimeInput, WeekInput,
    MonthInput, TimeInput, EmailInput, NumberInput, PasswordInput, PhoneNumberInput, UrlInput, Abbr,
    Alert, AlertDialog, Application, Article, Audio, Banner, Blockquote, Canvas, Caption, Caret,
    Code, ColorWell, ComboBox, EditableComboBox, Complementary, Comment, ContentDeletion,
    ContentInsertion, ContentInfo, Definition, DescriptionList, Details, Dialog, DisclosureTriangle,
    Document, EmbeddedObject, Emphasis, Feed, FigureCaption, Figure, Footer, Form, Grid, GridCell,
    Group, Header, Heading, Iframe, IframePresentational, ImeCandidate, Keyboard, Legend, LineBreak,
    ListBox, Log, Main, Mark, Marquee, Math, MenuBar, MenuItemCheckBox, MenuItemRadio,
    MenuListPopup, Meter, Navigation, Note, PluginObject, ProgressIndicator, RadioGroup, Region,
    RootWebArea, Ruby, RubyAnnotation, ScrollBar, ScrollView, Search, Section, SectionFooter,
    SectionHeader, Slider, SpinButton, Splitter, Status, Strong, Suggestion, SvgRoot, Tab, TabList,
    TabPanel, Term, Time, Timer, TitleBar, Toolbar, Tooltip, Tree, TreeGrid, Video, WebView, Window,
    PdfActionableHighlight, PdfRoot, GraphicsDocument, GraphicsObject, GraphicsSymbol, DocAbstract,
    DocAcknowledgements, DocAfterword, DocAppendix, DocBackLink, DocBiblioEntry, DocBibliography,
    DocBiblioRef, DocChapter, DocColophon, DocConclusion, DocCover, DocCredit, DocCredits,
    DocDedication, DocEndnote, DocEndnotes, DocEpigraph, DocEpilogue, DocErrata, DocExample,
    DocFootnote, DocForeword, DocGlossary, DocGlossRef, DocIndex, DocIntroduction, DocNoteRef,
    DocNotice, DocPageBreak, DocPageFooter, DocPageHeader, DocPageList, DocPart, DocPreface,
    DocPrologue, DocPullquote, DocQna, DocSubtitle, DocTip, DocToc, ListGrid, Terminal,
);

/// Converts a role name such as `ListBoxOption` to `list_box_option`.
fn snake_case(variant: &str) -> String {
    let mut out = String::with_capacity(variant.len() + 4);
    for (index, character) in variant.char_indices() {
        if character.is_ascii_uppercase() {
            if index > 0 {
                out.push('_');
            }
            out.push(character.to_ascii_lowercase());
        } else {
            out.push(character);
        }
    }
    out
}

/// Converts `list_box_option` to `ListBoxOption`. This is the inverse of
/// [`snake_case`].
fn pascal_case(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut capitalize = true;
    for character in name.chars() {
        if character == '_' {
            capitalize = true;
            continue;
        }
        if capitalize {
            out.extend(character.to_uppercase());
            capitalize = false;
        } else {
            out.push(character);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_declared_name_parses_back_to_a_role() {
        let names = role_names();
        assert!(names.len() > 150, "the role table looks truncated");
        for name in &names {
            assert!(
                role_from_name(name).is_some(),
                "`{name}` is declared but does not parse"
            );
        }
    }

    #[test]
    fn names_are_the_snake_case_of_the_variant_they_mirror() {
        assert_eq!(
            role_from_name("list_box_option"),
            Some(gpui::Role::ListBoxOption)
        );
        assert_eq!(role_from_name("combo_box"), Some(gpui::Role::ComboBox));
        assert_eq!(role_from_name("check_box"), Some(gpui::Role::CheckBox));
        assert!(role_names().contains(&"list_box_option".to_owned()));
    }

    /// The runtime reports the filtered role separately from unknown names.
    #[test]
    fn the_filtered_role_is_not_a_name_the_runtime_accepts() {
        assert_eq!(role_from_name(FILTERED_ROLE), None);
        assert!(!role_names().contains(&FILTERED_ROLE.to_owned()));
    }

    #[test]
    fn an_unknown_name_is_not_coerced_into_a_role() {
        assert_eq!(role_from_name("listbox"), None);
        assert_eq!(role_from_name(""), None);
        assert_eq!(role_from_name("Button"), None);
    }
}
