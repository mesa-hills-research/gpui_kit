use gpui::{
    Action, App, AsKeystroke, FocusHandle, Half, InteractiveElement as _, IntoElement, KeyBinding,
    KeyContext, Keystroke, ParentElement as _, Pixels, RenderOnce, StyleRefinement, Styled,
    StyledText, Window, div, prelude::FluentBuilder as _, px, relative, rems,
};

use crate::{ActiveTheme, StyledExt, h_flex};
use gpui_base::ink::TextMetrics;

/// A small, rounded keycap showing a keyboard shortcut. The whole shortcut (for
/// example, `Ctrl+Shift+Z` or `⇧⌘Z`) appears in the theme's monospace font. Use
/// `font_family` to select another font.
///
/// A sequence of keystrokes like `C-x C-s` in Emacs has one keycap per
/// keystroke.
#[derive(IntoElement, Clone, Debug)]
pub struct Kbd {
    style: StyleRefinement,
    /// The keystrokes, pressed one after another. Never empty.
    strokes: Vec<Keystroke>,
    appearance: bool,
    outline: bool,
    inline: bool,
}

impl From<Keystroke> for Kbd {
    fn from(stroke: Keystroke) -> Self {
        Self::new(stroke)
    }
}

impl Kbd {
    /// Create a new Kbd element with the given [`Keystroke`].
    pub fn new(stroke: Keystroke) -> Self {
        Self {
            style: StyleRefinement::default(),
            strokes: vec![stroke],
            appearance: true,
            outline: false,
            inline: false,
        }
    }

    /// The keystrokes this tag shows, pressed one after another.
    pub(crate) fn keystrokes(&self) -> &[Keystroke] {
        &self.strokes
    }

    /// Draw the key cap, default is `true`. Without it the shortcut shows
    /// as plain text.
    pub fn appearance(mut self, appearance: bool) -> Self {
        self.appearance = appearance;
        self
    }

    /// Draw the key cap on the theme's background rather than its muted
    /// color, default is `false`.
    pub fn outline(mut self) -> Self {
        self.outline = true;
        self
    }

    /// Fits the key cap into a sentence, default is `false`. Its letters are nearly as large as the
    /// sentence's and stand on the same baseline.
    ///
    /// Put it between the texts of an [`h_flex`], which centers what's in it.
    ///
    /// ```
    /// # use gpui::{Keystroke, ParentElement as _, Styled as _};
    /// # use gpui_component::{h_flex, kbd::Kbd};
    /// let save = Kbd::new(Keystroke::parse("ctrl-s").unwrap());
    /// h_flex().gap_1().child("Hold").child(save.inline()).child("to save");
    /// ```
    pub fn inline(mut self) -> Self {
        self.inline = true;
        self
    }

    /// Return the first keybinding for the given action and context.
    pub fn binding_for_action(
        action: &dyn Action,
        context: Option<&str>,
        window: &Window,
    ) -> Option<Self> {
        let key_context = context.and_then(|context| KeyContext::parse(context).ok());
        let binding = match key_context {
            Some(context) => {
                window.highest_precedence_binding_for_action_in_context(action, context)
            }
            None => window.highest_precedence_binding_for_action(action),
        }?;

        Self::from_binding(&binding)
    }

    /// Return the first keybinding for the given action and focus handle.
    ///
    /// GPUI resolves the handle in the previously rendered frame, so this
    /// finds nothing for a handle whose element is drawn for the first time
    /// in the current frame.
    pub fn binding_for_action_in(
        action: &dyn Action,
        focus_handle: &FocusHandle,
        window: &Window,
    ) -> Option<Self> {
        let binding = window.highest_precedence_binding_for_action_in(action, focus_handle)?;
        Self::from_binding(&binding)
    }

    /// Return the first keybinding for the given action that was registered
    /// without a key context, so it applies wherever focus is.
    pub fn global_binding_for_action(action: &dyn Action, window: &Window) -> Option<Self> {
        let binding = window
            .highest_precedence_binding_for_action_in_context(action, KeyContext::default())?;
        Self::from_binding(&binding)
    }

    fn from_binding(binding: &KeyBinding) -> Option<Self> {
        let strokes: Vec<Keystroke> = binding
            .keystrokes()
            .iter()
            .map(|stroke| stroke.as_keystroke().clone())
            .collect();
        (!strokes.is_empty()).then(|| Self {
            style: StyleRefinement::default(),
            strokes,
            appearance: true,
            outline: false,
            inline: false,
        })
    }

    /// Return the Platform specific keybinding string by KeyStroke
    ///
    /// macOS: https://support.apple.com/en-us/HT201236
    /// Windows: https://support.microsoft.com/en-us/windows/keyboard-shortcuts-in-windows-dcc61a57-8ff0-cffe-9796-cb9706c75eec
    pub fn format(key: &Keystroke) -> String {
        #[cfg(target_os = "macos")]
        const SEPARATOR: &str = "";
        #[cfg(not(target_os = "macos"))]
        const SEPARATOR: &str = "+";

        let mut parts = vec![];

        // Use modifier order ⌃⌥⇧⌘ on macOS and Ctrl+Alt+Shift+Win on Windows.

        if key.modifiers.control {
            #[cfg(target_os = "macos")]
            parts.push("⌃");

            #[cfg(not(target_os = "macos"))]
            parts.push("Ctrl");
        }

        if key.modifiers.alt {
            #[cfg(target_os = "macos")]
            parts.push("⌥");

            #[cfg(not(target_os = "macos"))]
            parts.push("Alt");
        }

        if key.modifiers.shift {
            #[cfg(target_os = "macos")]
            parts.push("⇧");

            #[cfg(not(target_os = "macos"))]
            parts.push("Shift");
        }

        if key.modifiers.platform {
            #[cfg(target_os = "macos")]
            parts.push("⌘");

            #[cfg(not(target_os = "macos"))]
            parts.push("Win");
        }

        let mut keys = String::new();
        let key_str = key.key.as_str();
        match key_str {
            #[cfg(target_os = "macos")]
            "ctrl" => keys.push('⌃'),
            #[cfg(not(target_os = "macos"))]
            "ctrl" => keys.push_str("Ctrl"),
            #[cfg(target_os = "macos")]
            "alt" => keys.push('⌥'),
            #[cfg(not(target_os = "macos"))]
            "alt" => keys.push_str("Alt"),
            #[cfg(target_os = "macos")]
            "shift" => keys.push('⇧'),
            #[cfg(not(target_os = "macos"))]
            "shift" => keys.push_str("Shift"),
            #[cfg(target_os = "macos")]
            "cmd" => keys.push('⌘'),
            #[cfg(not(target_os = "macos"))]
            "cmd" => keys.push_str("Win"),
            #[cfg(target_os = "macos")]
            "space" => keys.push_str("Space"),
            #[cfg(target_os = "macos")]
            "backspace" => keys.push('⌫'),
            #[cfg(not(target_os = "macos"))]
            "backspace" => keys.push_str("Backspace"),
            #[cfg(target_os = "macos")]
            "delete" => keys.push('⌦'),
            #[cfg(not(target_os = "macos"))]
            "delete" => keys.push_str("Delete"),
            #[cfg(target_os = "macos")]
            "escape" => keys.push('⎋'),
            #[cfg(not(target_os = "macos"))]
            "escape" => keys.push_str("Esc"),
            #[cfg(target_os = "macos")]
            "enter" => keys.push('⏎'),
            #[cfg(not(target_os = "macos"))]
            "enter" => keys.push_str("Enter"),
            "pagedown" => keys.push_str("Page Down"),
            "pageup" => keys.push_str("Page Up"),
            #[cfg(target_os = "macos")]
            "left" => keys.push('←'),
            #[cfg(not(target_os = "macos"))]
            "left" => keys.push_str("Left"),
            #[cfg(target_os = "macos")]
            "right" => keys.push('→'),
            #[cfg(not(target_os = "macos"))]
            "right" => keys.push_str("Right"),
            #[cfg(target_os = "macos")]
            "up" => keys.push('↑'),
            #[cfg(not(target_os = "macos"))]
            "up" => keys.push_str("Up"),
            #[cfg(target_os = "macos")]
            "down" => keys.push('↓'),
            #[cfg(not(target_os = "macos"))]
            "down" => keys.push_str("Down"),
            _ => {
                if key_str.len() == 1 {
                    keys.push_str(&key_str.to_uppercase());
                } else {
                    let mut chars = key_str.chars();
                    if let Some(first_char) = chars.next() {
                        keys.push_str(&format!(
                            "{}{}",
                            first_char.to_uppercase(),
                            chars.collect::<String>()
                        ));
                    } else {
                        keys.push_str(&key_str);
                    }
                }
            }
        }

        parts.push(&keys);
        parts.join(SEPARATOR)
    }
}

impl Styled for Kbd {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// How a key cap fits the sentence around it.
#[derive(Clone, Copy)]
struct InSentence {
    /// The size of its letters.
    size: Pixels,
    /// The space above and below its letters.
    space: Pixels,
    /// The height of the sentence's line.
    line_height: Pixels,
    /// The part of the line that's below its baseline.
    below: Pixels,
}

impl InSentence {
    fn new(window: &Window) -> Self {
        let line = TextMetrics::of(&window.text_style(), window);
        let size = line.font_size * 0.9;
        Self {
            size,
            space: window.pixel_snap(size * 0.24),
            line_height: line.line_height,
            below: line.line_height - window.pixel_snap(line.baseline()),
        }
    }
}

impl RenderOnce for Kbd {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let label = self
            .strokes
            .iter()
            .map(Self::format)
            .collect::<Vec<_>>()
            .join(" ");
        if !self.appearance {
            return label.into_any_element();
        }

        let theme = cx.theme();
        // The edge is drawn from the hint's own text color, so the key keeps
        // its outline on any surface, a menu's highlighted row among them.
        let edge = theme.muted_foreground.opacity(0.35);
        let background = if self.outline {
            theme.tokens.background
        } else {
            theme.tokens.muted
        };
        // Give each key a thin border with a heavier bottom edge and show the
        // shortcut in small text.
        let in_sentence = self.inline.then(|| InSentence::new(window));
        let cap = |text: String| {
            div()
                .map(|this| match in_sentence {
                    // The space above the letters makes up for the heavier edge below them.
                    Some(InSentence { size, space, .. }) => {
                        this.px(size * 0.35).pt(space + px(1.)).pb(space)
                    }
                    None => this.px_1().py(px(1.)).min_w_5().text_center(),
                })
                .whitespace_nowrap()
                .rounded(theme.radius.half().min(px(4.)))
                .border_1()
                .border_b_2()
                .border_color(edge)
                .bg(background)
                .when_some(theme.control_depth(), |cap, relief| {
                    relief.raised(cap.bg(theme.tokens.button))
                })
                .map(|this| match in_sentence {
                    Some(_) => this.child(StyledText::new(text).text_box_trim()),
                    None => this.child(text),
                })
        };
        let selector = self
            .strokes
            .iter()
            .map(Keystroke::unparse)
            .collect::<Vec<_>>()
            .join(" ");

        // Apply the element's style to the keycap for one keystroke or to the
        // row of keycaps for a sequence.
        let element = if self.strokes.len() == 1 {
            cap(label)
        } else {
            h_flex()
                .gap_0p5()
                .children(self.strokes.iter().map(|stroke| cap(Self::format(stroke))))
        };
        let element = element
            // Let tests check whether this frame painted a shortcut hint.
            // Outside test-support builds this does nothing.
            .debug_selector(|| format!("kbd:{selector}"))
            .flex_shrink_0()
            .text_color(theme.muted_foreground)
            .font_family(theme.mono_font_family.clone())
            .font_features(theme.mono_font_features.clone())
            // A monospace font looks larger than the interface font at the
            // same size, so the cap's text is a step smaller than extra small.
            .map(|this| match in_sentence {
                Some(line) => this.text_size(line.size),
                None => this.text_size(rems(0.6875)),
            })
            .line_height(relative(1.))
            .refine_style(&self.style);
        let Some(line) = in_sentence else {
            return element.into_any_element();
        };
        // The letters end where the space and the edge below them begin, so this puts them on the baseline
        // whatever the fonts say about their capitals.
        div()
            .flex()
            .flex_shrink_0()
            .items_end()
            .h(line.line_height)
            .child(element.mb(line.below - line.space - px(2.)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    /// A binding of several keystrokes keeps them all, in order.
    #[test]
    fn a_binding_keeps_every_keystroke() {
        use super::Kbd;
        use gpui::{KeyBinding, Keystroke, NoAction};

        let kbd = Kbd::from_binding(&KeyBinding::new("ctrl-x ctrl-s", NoAction, None)).unwrap();
        assert_eq!(
            kbd.keystrokes(),
            [
                Keystroke::parse("ctrl-x").unwrap(),
                Keystroke::parse("ctrl-s").unwrap()
            ]
        );
        let kbd = Kbd::from_binding(&KeyBinding::new("ctrl-shift-z", NoAction, None)).unwrap();
        assert_eq!(
            kbd.keystrokes(),
            [Keystroke::parse("ctrl-shift-z").unwrap()]
        );
    }

    #[test]
    fn test_format() {
        use super::Kbd;
        use gpui::Keystroke;

        if cfg!(target_os = "macos") {
            assert_eq!(Kbd::format(&Keystroke::parse("cmd-a").unwrap()), "⌘A");
            assert_eq!(Kbd::format(&Keystroke::parse("cmd--").unwrap()), "⌘-");
            assert_eq!(Kbd::format(&Keystroke::parse("cmd-+").unwrap()), "⌘+");
            assert_eq!(Kbd::format(&Keystroke::parse("cmd-enter").unwrap()), "⌘⏎");
            assert_eq!(
                Kbd::format(&Keystroke::parse("secondary-f12").unwrap()),
                "⌘F12"
            );
            assert_eq!(
                Kbd::format(&Keystroke::parse("shift-pagedown").unwrap()),
                "⇧Page Down"
            );
            assert_eq!(
                Kbd::format(&Keystroke::parse("shift-pageup").unwrap()),
                "⇧Page Up"
            );
            assert_eq!(
                Kbd::format(&Keystroke::parse("shift-space").unwrap()),
                "⇧Space"
            );
            assert_eq!(Kbd::format(&Keystroke::parse("cmd-ctrl-a").unwrap()), "⌃⌘A");
            assert_eq!(
                Kbd::format(&Keystroke::parse("cmd-alt-backspace").unwrap()),
                "⌥⌘⌫"
            );
            assert_eq!(
                Kbd::format(&Keystroke::parse("shift-delete").unwrap()),
                "⇧⌦"
            );
            assert_eq!(
                Kbd::format(&Keystroke::parse("cmd-ctrl-shift-a").unwrap()),
                "⌃⇧⌘A"
            );
            assert_eq!(
                Kbd::format(&Keystroke::parse("cmd-ctrl-shift-alt-a").unwrap()),
                "⌃⌥⇧⌘A"
            );
        } else {
            assert_eq!(Kbd::format(&Keystroke::parse("a").unwrap()), "A");
            assert_eq!(Kbd::format(&Keystroke::parse("ctrl-a").unwrap()), "Ctrl+A");
            assert_eq!(
                Kbd::format(&Keystroke::parse("shift-space").unwrap()),
                "Shift+Space"
            );
            assert_eq!(
                Kbd::format(&Keystroke::parse("ctrl-alt-a").unwrap()),
                "Ctrl+Alt+A"
            );
            assert_eq!(
                Kbd::format(&Keystroke::parse("ctrl-alt-shift-a").unwrap()),
                "Ctrl+Alt+Shift+A"
            );
            assert_eq!(
                Kbd::format(&Keystroke::parse("ctrl-alt-shift-win-a").unwrap()),
                "Ctrl+Alt+Shift+Win+A"
            );
            assert_eq!(
                Kbd::format(&Keystroke::parse("ctrl-shift-backspace").unwrap()),
                "Ctrl+Shift+Backspace"
            );
            assert_eq!(
                Kbd::format(&Keystroke::parse("alt-delete").unwrap()),
                "Alt+Delete"
            );
            assert_eq!(
                Kbd::format(&Keystroke::parse("alt-tab").unwrap()),
                "Alt+Tab"
            );
        }
    }
}
