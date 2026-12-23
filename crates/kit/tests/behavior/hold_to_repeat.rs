use super::*;

use sitka_gpui::component::{
    behavior::HoldToRepeat,
    calendar::{Calendar, CalendarState},
    carousel::{
        Carousel, CarouselContent, CarouselItem, CarouselNext, CarouselPrevious, CarouselState,
    },
    input::{InputState, NumberInput},
    pagination::Pagination,
};
use sitka_gpui::{TouchEvent, TouchId, TouchPhase, VisualTestContext};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stepper {
    Number,
    Calendar,
    Pagination,
    Carousel,
}

const STEPPERS: [Stepper; 4] = [
    Stepper::Number,
    Stepper::Calendar,
    Stepper::Pagination,
    Stepper::Carousel,
];

struct Steps {
    stepper: Stepper,
    own: Setting<HoldToRepeat>,
    number: Entity<InputState>,
    calendar: Entity<CalendarState>,
    carousel: Entity<CarouselState>,
    page: usize,
}

impl Render for Steps {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let own = self.own;
        div().size_full().p(px(60.)).child(match self.stepper {
            Stepper::Number => div()
                .w(px(200.))
                .child(NumberInput::new(&self.number).hold_to_repeat(own)),
            Stepper::Calendar => div().child(Calendar::new(&self.calendar).hold_to_repeat(own)),
            Stepper::Pagination => div().child(
                Pagination::new("pages")
                    .current_page(self.page)
                    .total_pages(200)
                    .hold_to_repeat(own)
                    .on_click(cx.listener(|this, page, _, cx| {
                        this.page = *page;
                        cx.notify();
                    })),
            ),
            Stepper::Carousel => {
                let state = &self.carousel;
                let slides = (0..60).map(|ix| CarouselItem::new(ix, ix, state).child(label(ix)));
                div().w(px(200.)).child(
                    Carousel::new("slides", state)
                        .child(CarouselContent::new(state).children(slides))
                        .child(CarouselPrevious::new(state).hold_to_repeat(own))
                        .child(CarouselNext::new(state).hold_to_repeat(own)),
                )
            }
        })
    }
}

struct Holder<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    steps: Entity<Steps>,
}

impl<'a> Holder<'a> {
    fn open(cx: &'a mut TestAppContext, stepper: Stepper, own: Setting<HoldToRepeat>) -> Self {
        cx.update(|cx| {
            if cx.try_global::<sitka_gpui::component::Theme>().is_none() {
                sitka_gpui::init(cx);
            }
            cx.set_reduce_motion(true);
        });
        let (window, steps) =
            common::open_window(cx, Some(size(px(600.), px(500.))), |window, cx| {
                cx.new(|cx| Steps {
                    stepper,
                    own,
                    number: cx.new(|cx| {
                        InputState::new(window, cx)
                            .default_value("7")
                            .step(1.)
                            .max(1000.)
                    }),
                    calendar: cx.new(|cx| CalendarState::new(window, cx)),
                    carousel: cx.new(|_| CarouselState::new(60)),
                    page: 7,
                })
            });
        let mut holder = Self {
            cx,
            window: window.into(),
            steps,
        };
        holder.settle();
        holder.settle();
        holder
    }

    fn update<R>(&mut self, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        self.cx
            .update_window(self.window, |_, window, cx| f(window, cx))
            .unwrap()
    }

    fn settle(&mut self) {
        self.cx.run_until_parked();
        self.update(|window, cx| window.render_frame(cx));
        self.cx.run_until_parked();
    }

    fn send(&mut self, event: impl InputEvent) {
        let event = event.to_platform_input();
        self.update(|window, cx| {
            window.dispatch_event(event, cx);
        });
        self.settle();
    }

    /// Lets the time pass in steps of 10 ms, as timers do.
    fn wait(&mut self, ms: u64) {
        for _ in 0..ms / 10 {
            self.cx
                .background_executor
                .advance_clock(Duration::from_millis(10));
            self.settle();
        }
    }

    /// Where the button is that goes on.
    fn next(&mut self) -> Point<Pixels> {
        let stepper = self.steps.read_with(self.cx, |steps, _| steps.stepper);
        let buttons = self.update(|window, _| snapshots(window));
        let is_next = |button: &&ElementSnapshot| {
            let id = button.path().last().map(|id| format!("{id:?}"));
            let id = id.unwrap_or_default();
            match stepper {
                Stepper::Number => id.contains("increment"),
                Stepper::Calendar => id.contains("calendar-next"),
                Stepper::Pagination => id == "Name(\"next\")",
                Stepper::Carousel => id.contains("next"),
            }
        };
        let button = buttons.iter().find(is_next).expect("the next button");
        button.bounds().center()
    }

    fn move_to(&mut self, position: Point<Pixels>, pressed_button: Option<MouseButton>) {
        self.send(MouseMoveEvent {
            position,
            pressed_button,
            modifiers: Default::default(),
        });
    }

    fn press(&mut self) -> Point<Pixels> {
        let position = self.next();
        self.move_to(position, None);
        self.send(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        });
        position
    }

    fn release(&mut self, position: Point<Pixels>) {
        self.send(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 1,
        });
    }

    /// The number, page, slide, or month, counted from any start.
    fn value(&mut self) -> i64 {
        self.steps
            .read_with(self.cx, |steps, cx| match steps.stepper {
                Stepper::Number => steps.number.read(cx).value().parse().unwrap(),
                Stepper::Calendar => {
                    let calendar = steps.calendar.read(cx);
                    i64::from(calendar.current_year()) * 12 + i64::from(calendar.current_month())
                }
                Stepper::Pagination => steps.page as i64,
                Stepper::Carousel => steps.carousel.read(cx).selected_index().unwrap_or(0) as i64,
            })
    }
}

#[sitka_gpui::test]
fn a_held_button_goes_on(cx: &mut TestAppContext) {
    for stepper in STEPPERS {
        let mut holder = Holder::open(cx, stepper, Setting::Inherit);
        let start = holder.value();
        let next = holder.press();
        assert_eq!(holder.value(), start + 1, "{stepper:?}, at once");
        holder.wait(390);
        assert_eq!(holder.value(), start + 1, "{stepper:?}, after 390 ms");
        holder.wait(10);
        assert_eq!(holder.value(), start + 2, "{stepper:?}, after 400 ms");
        holder.wait(300);
        assert_eq!(holder.value(), start + 7, "{stepper:?}, after 700 ms");
        holder.release(next);
        assert_eq!(holder.value(), start + 7, "{stepper:?}, let go");
        holder.wait(1000);
        assert_eq!(holder.value(), start + 7, "{stepper:?}, later");
    }
}

/// Numbers and pages go faster after 2 s. Months and slides don't.
#[sitka_gpui::test]
fn a_button_held_for_long_takes_bigger_steps(cx: &mut TestAppContext) {
    for stepper in STEPPERS {
        let mut holder = Holder::open(cx, stepper, Setting::Inherit);
        let next = holder.press();
        holder.wait(2100);
        let before = holder.value();
        holder.wait(600);
        let after = holder.value();
        holder.release(next);
        if matches!(stepper, Stepper::Number | Stepper::Pagination) {
            assert_eq!((before % 5, after % 5), (0, 0), "{stepper:?}");
            assert_eq!(after - before, 25, "{stepper:?}");
        } else {
            assert_eq!(after - before, 10, "{stepper:?}");
        }
    }
}

/// With the setting off, a click takes one step, when it's let go.
#[sitka_gpui::test]
fn an_application_can_ask_for_one_step_per_click(cx: &mut TestAppContext) {
    for stepper in STEPPERS {
        let mut holder = Holder::open(cx, stepper, false.into());
        let start = holder.value();
        let next = holder.press();
        holder.wait(2000);
        assert_eq!(holder.value(), start, "{stepper:?}, held");
        holder.release(next);
        assert_eq!(holder.value(), start + 1, "{stepper:?}, let go");
    }
}

/// A pointer that slides off the button holds it still. Back on it, the button goes on.
#[sitka_gpui::test]
fn a_held_button_waits_while_the_pointer_is_off_it(cx: &mut TestAppContext) {
    for stepper in STEPPERS {
        let mut holder = Holder::open(cx, stepper, Setting::Inherit);
        let next = holder.press();
        holder.wait(460);
        let held = Some(MouseButton::Left);
        holder.move_to(next + point(px(0.), px(60.)), held);
        let value = holder.value();
        holder.wait(300);
        assert_eq!(holder.value(), value, "{stepper:?}, off the button");
        holder.move_to(next, held);
        holder.wait(120);
        assert_eq!(holder.value(), value + 2, "{stepper:?}, back on it");
        // The release went to another window.
        holder.move_to(next, None);
        holder.wait(300);
        assert_eq!(holder.value(), value + 2, "{stepper:?}, let go elsewhere");
    }
}

/// The release of a press may go to another window, and nobody moves the pointer in one they've left.
#[sitka_gpui::test]
fn a_held_button_stops_when_the_window_is_left(cx: &mut TestAppContext) {
    for stepper in STEPPERS {
        let mut holder = Holder::open(cx, stepper, Setting::Inherit);
        let mut window = VisualTestContext::from_window(holder.window, holder.cx);
        window.update(|window, _| window.activate_window());
        holder.settle();
        assert!(holder.update(|window, _| window.is_window_active()));
        let next = holder.press();
        holder.wait(460);
        let value = holder.value();
        window.deactivate_window();
        // The pointer is still on the button.
        holder.move_to(next, Some(MouseButton::Left));
        holder.wait(1000);
        assert_eq!(holder.value(), value, "{stepper:?}");
        window.update(|window, _| window.activate_window());
        holder.move_to(next, Some(MouseButton::Left));
        holder.wait(1000);
        assert_eq!(holder.value(), value, "{stepper:?}, back in the window");
    }
}

/// A tap takes one step. A finger that stays goes on after 600 ms, and one that scrolls takes none.
#[sitka_gpui::test]
fn a_finger_steps_when_it_lifts_or_stays(cx: &mut TestAppContext) {
    for stepper in STEPPERS {
        let mut holder = Holder::open(cx, stepper, Setting::Inherit);
        let next = holder.next();
        let start = holder.value();
        let touch = |phase, position| TouchEvent {
            id: TouchId(1),
            phase,
            position,
            predicted_position: None,
            force: None,
        };
        holder.send(touch(TouchPhase::Started, next));
        holder.wait(100);
        assert_eq!(holder.value(), start, "{stepper:?}, down");
        holder.send(touch(TouchPhase::Ended, next));
        assert_eq!(holder.value(), start + 1, "{stepper:?}, a tap");
        holder.wait(1000);
        assert_eq!(holder.value(), start + 1, "{stepper:?}, after the tap");

        let next = holder.next();
        holder.send(touch(TouchPhase::Started, next));
        holder.wait(590);
        assert_eq!(holder.value(), start + 1, "{stepper:?}, after 590 ms");
        holder.wait(10);
        assert_eq!(holder.value(), start + 2, "{stepper:?}, after 600 ms");
        holder.wait(120);
        assert_eq!(holder.value(), start + 4, "{stepper:?}, after 720 ms");
        holder.send(touch(TouchPhase::Ended, next));
        holder.wait(300);
        assert_eq!(holder.value(), start + 4, "{stepper:?}, lifted");

        let next = holder.next();
        holder.send(touch(TouchPhase::Started, next));
        holder.send(touch(TouchPhase::Moved, next + point(px(0.), px(30.))));
        holder.wait(1000);
        holder.send(touch(TouchPhase::Ended, next + point(px(0.), px(30.))));
        assert_eq!(holder.value(), start + 4, "{stepper:?}, scrolled");
    }
}

/// Steps of 0.1 add up to round numbers, and the largest one is the end.
#[sitka_gpui::test]
fn bigger_steps_of_a_fraction_are_round(cx: &mut TestAppContext) {
    let mut holder = Holder::open(cx, Stepper::Number, Setting::Inherit);
    let number = holder
        .steps
        .read_with(holder.cx, |steps, _| steps.number.clone());
    let steps = holder.steps.clone();
    holder.update(|window, cx| {
        steps.update(cx, |steps, cx| {
            steps.number = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value("0.2")
                    .step(0.1)
                    .max(6.)
            });
            cx.notify();
        })
    });
    drop(number);
    holder.settle();
    let next = holder.press();
    let value = |holder: &mut Holder| {
        holder
            .steps
            .read_with(holder.cx, |steps, cx| steps.number.read(cx).value())
    };
    holder.wait(1990);
    let mut last = value(&mut holder);
    assert_eq!(last, "3.0");
    let mut seen = Vec::new();
    for _ in 0..8 {
        holder.wait(120);
        let now = value(&mut holder);
        if now != last {
            seen.push(now.to_string());
        }
        last = now;
    }
    assert_eq!(seen, ["3.5", "4.0", "4.5", "5.0", "5.5", "6.0"]);
    holder.release(next);
}
