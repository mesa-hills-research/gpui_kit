use super::*;

/// A menu as wide as its items.
struct FittedMenu(Entity<PopupMenu>);

impl Render for FittedMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        page(cx).child(div().flex().child(self.0.clone()))
    }
}

/// The pointer rests on `Save` on its way from `Recent` to the submenu. `Recent` is the only
/// highlighted row of its menu.
fn towards_the_submenu(mode: ThemeMode) -> Screenshot {
    let mut app = app(mode);
    let window = open(&mut app, (340., 200.), SCALE, |window, cx| {
        let menu = PopupMenu::build(window, cx, |menu, window, cx| {
            menu.min_w(px(150.))
                .max_w(px(150.))
                .menu("New", Box::new(Save))
                .submenu("Recent", window, cx, |menu, _, _| {
                    menu.menu("Budget", Box::new(Save))
                        .menu("Letter", Box::new(Save))
                        .menu("Plan", Box::new(Save))
                })
                .menu("Save", Box::new(Save))
                .menu("Save As", Box::new(Save))
                .menu("Close", Box::new(Save))
        });
        menu.read(cx).focus_handle(cx).focus(window, cx);
        FittedMenu(menu)
    });
    act(&mut app, window, |window, cx| {
        window.render_frame(cx);
        let start = window.find(1usize).bounds().center();
        let save = window.find(2usize).bounds();
        let end = start + sitka_gpui::point(px(32.), px(24.));
        assert!(save.contains(&end));
        for step in 0..=4 {
            window.dispatch_event(
                sitka_gpui::MouseMoveEvent {
                    position: start + (end - start) * (step as f32 / 4.),
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        }
        assert!(window.try_find("submenu").is_some());
    });
    app.capture(window).unwrap()
}

#[test]
fn menu_towards_the_submenu() {
    goldens().assert(
        "menu-towards-submenu",
        &towards_the_submenu(ThemeMode::Light),
    );
}

#[test]
fn menu_towards_the_submenu_dark() {
    goldens().assert(
        "menu-towards-submenu-dark",
        &towards_the_submenu(ThemeMode::Dark),
    );
}
