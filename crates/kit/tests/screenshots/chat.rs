//! People, files, and messages.

use sitka_gpui::component::{
    Icon,
    attachment::{
        Attachment, AttachmentContent, AttachmentDescription, AttachmentGroup, AttachmentMedia,
        AttachmentStatus, AttachmentTitle,
    },
    avatar::{Avatar, AvatarGroup},
    bubble::{Bubble, BubbleVariant},
    h_flex,
    message::{Message, MessageAlignment, MessageContent},
    message_scroller::{MessageScroller, MessageScrollerState},
};

use super::*;

struct Avatars;

impl Render for Avatars {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = || h_flex().gap_2();
        let named = |name: &'static str| Avatar::new().name(name);
        let people = || ["Ada Lovelace", "Élodie", "Åse Øberg", "Grace Hopper", "Bo"].map(named);
        page(cx)
            .child(
                row()
                    .children(people())
                    .child(Avatar::new())
                    .child(named("Ada Lovelace").large()),
            )
            .child(
                row()
                    .child(named("Ada Lovelace").xsmall())
                    .child(named("Ada Lovelace").small())
                    .children([20., 32., 40., 64.].map(|side| {
                        named("Ada Lovelace").with_size(sitka_gpui::component::Size::Size(px(side)))
                    })),
            )
            .child(
                row()
                    .child(named("Ada Lovelace").src(picture(120, 40, 210)))
                    .child(named("Ada Lovelace").src(picture(40, 120, 150)))
                    .child(named("Ada Lovelace").src("missing.png"))
                    .child(Avatar::new().src("missing.png")),
            )
            .child(
                row()
                    .gap_6()
                    .child(AvatarGroup::new().children(people()).limit(3).ellipsis())
                    .child(
                        AvatarGroup::new()
                            .children(people())
                            .limit(4)
                            .ellipsis()
                            .small(),
                    ),
            )
    }
}

fn avatars(mode: ThemeMode) -> Screenshot {
    let mut app = app(mode);
    let window = open(&mut app, (480., 330.), SCALE, |_, _| Avatars);
    app.run_until_parked();
    app.capture(window).unwrap()
}

/// Shows initials in their colors and in each size, pictures that aren't square, the initials of
/// pictures that can't be loaded, and groups with more avatars than they show.
#[test]
fn avatars_light() {
    goldens().assert("avatars", &avatars(ThemeMode::Light));
}

#[test]
fn avatars_dark() {
    goldens().assert("avatars-dark", &avatars(ThemeMode::Dark));
}

struct Files;

impl Render for Files {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let file = |name: &'static str| {
            Attachment::new()
                .id(name)
                .media(AttachmentMedia::new().child(Icon::new(IconName::File)))
                .content(
                    AttachmentContent::new()
                        .title(AttachmentTitle::new(name))
                        .description(AttachmentDescription::new("PDF")),
                )
                .on_click(|_, _, _| {})
                .on_remove(|_, _, _| {})
                .on_retry(|_, _, _| {})
        };
        let row = |id: &'static str, names: [&'static str; 2]| {
            AttachmentGroup::new(id).children(names.map(file))
        };
        page(cx)
            .child(row("first", ["statement.pdf", "agenda.pdf"]))
            .child(row("second", ["plan\u{202e}b.pdf", "minutes.pdf"]))
            .child(file("notes.pdf").status(AttachmentStatus::Failed))
    }
}

/// Shows an attachment with the keyboard focus, whose ring fits into its row, one whose button to
/// remove it has the focus, and one under the pointer, which is on the control that tries again.
#[test]
fn attachments() {
    for (name, tabs, pointer) in [
        ("attachment-focus", 1, None),
        ("attachment-remove-focus", 2, None),
        ("attachment-retry-hover", 0, Some("retry")),
    ] {
        let mut app = app(ThemeMode::Light);
        let window = open(&mut app, (540., 260.), SCALE, |_, _| Files);
        for _ in 0..tabs {
            act(&mut app, window, |window, cx| window.press("tab", cx));
        }
        if let Some(part) = pointer {
            act(&mut app, window, |window, cx| {
                window.hover((sitka_gpui::ElementId::from("notes.pdf"), part), cx)
            });
        }
        app.run_until_parked();
        goldens().assert(name, &app.capture(window).unwrap());
    }
}

struct Talk(Entity<MessageScrollerState>);

impl Render for Talk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let talk = MessageScroller::new("talk", self.0.clone(), |index, _, _| {
            let (alignment, variant) = match index % 3 {
                1 => (MessageAlignment::End, BubbleVariant::Filled),
                _ => (MessageAlignment::Start, BubbleVariant::Secondary),
            };
            Message::new().alignment(alignment).content(
                MessageContent::new().bubble(
                    Bubble::new()
                        .with_variant(variant)
                        .child(format!("Message {}", index + 1)),
                ),
            )
        });
        page(cx).child(
            div()
                .flex_1()
                .min_h_0()
                .border_1()
                .border_color(cx.theme().border)
                .child(talk),
        )
    }
}

/// Shows a conversation with the keyboard focus after a page up, with the ring inside its edge and
/// the button to its end.
#[test]
fn message_scroller_focus() {
    let mut app = app(ThemeMode::Light);
    let window = open(&mut app, (360., 280.), SCALE, |_, cx| {
        Talk(cx.new(|cx| MessageScrollerState::new(14, cx)))
    });
    app.capture(window).unwrap();
    for key in ["tab", "pageup"] {
        act(&mut app, window, |window, cx| window.press(key, cx));
        app.run_until_parked();
        app.capture(window).unwrap();
    }
    app.advance_clock(Duration::from_millis(400));
    goldens().assert("message-scroller-focus", &app.capture(window).unwrap());
}
