use super::*;

use std::{cell::RefCell, rc::Rc};

use sitka_gpui::VisualTestContext;
use sitka_gpui::component::{
    IconName,
    behavior::LoadingDelay,
    input::{Input, InputState},
    progress::{Progress, ProgressCircle},
    skeleton::Skeleton,
    spinner::Spinner,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Loader {
    Button,
    Input,
    Spinner,
    Skeleton,
    List,
    Table,
}

struct Files {
    rows: usize,
    loading: bool,
    log: Rc<RefCell<Vec<usize>>>,
    current: Option<IndexPath>,
}

impl ListDelegate for Files {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.rows
    }

    fn loading(&self, _: &App) -> bool {
        self.loading
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        Some(ListItem::new(ix.row).child(label(ix.row)))
    }

    /// Written without a thought for the time that the list waits.
    fn render_loading(
        &mut self,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div().size_full().child(Spinner::new())
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div().id("empty").test_support().size_full()
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.current = ix;
    }

    fn confirm(&mut self, _: bool, _: &mut Window, _: &mut Context<ListState<Self>>) {
        self.log.borrow_mut().extend(self.current.map(|ix| ix.row));
    }
}

impl TableDelegate for Files {
    fn columns_count(&self, _: &App) -> usize {
        1
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows
    }

    fn loading(&self, _: &App) -> bool {
        self.loading
    }

    fn column(&self, _: usize, _: &App) -> Column {
        Column::new("name", "Name").width(px(100.))
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        _: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        label(row_ix)
    }
}

struct Page {
    loader: Loader,
    loading: bool,
    own: Setting<LoadingDelay>,
    log: Rc<RefCell<Vec<usize>>>,
    input: Entity<InputState>,
    list: Entity<ListState<Files>>,
    table: Entity<TableState<Files>>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let log = self.log.clone();
        div()
            .size_full()
            .child(
                div()
                    .id("page")
                    .test_support()
                    .w(px(300.))
                    .h(px(200.))
                    .map(|this| match self.loader {
                        Loader::Button => this.child(
                            Button::new("save")
                                .icon(IconName::Check)
                                .label("Save")
                                .loading(self.loading)
                                .loading_delay(self.own)
                                .on_click(move |_, _, _| log.borrow_mut().push(0)),
                        ),
                        Loader::Input => {
                            this.child(Input::new(&self.input).loading_delay(self.own))
                        }
                        Loader::Spinner => this.when(self.loading, |this| {
                            this.child(Spinner::new().loading_delay(self.own))
                        }),
                        Loader::Skeleton => this.when(self.loading, |this| {
                            this.child(Skeleton::new().loading_delay(self.own))
                        }),
                        Loader::List => this.child(List::new(&self.list).loading_delay(self.own)),
                        Loader::Table => {
                            this.child(DataTable::new(&self.table).loading_delay(self.own))
                        }
                    }),
            )
    }
}

struct Loading<'a> {
    cx: VisualTestContext,
    page: Entity<Page>,
    log: Rc<RefCell<Vec<usize>>>,
    _cx: std::marker::PhantomData<&'a ()>,
}

impl Loading<'_> {
    fn open(cx: &mut TestAppContext, loader: Loader, own: Setting<LoadingDelay>) -> Self {
        cx.update(|cx| {
            if cx.try_global::<sitka_gpui::component::Theme>().is_none() {
                sitka_gpui::init(cx);
            }
        });
        let log = Rc::new(RefCell::new(Vec::new()));
        let files = |log: &Rc<RefCell<Vec<usize>>>| Files {
            rows: 3,
            loading: false,
            log: log.clone(),
            current: None,
        };
        let (window, page) =
            common::open_window(cx, Some(size(px(400.), px(300.))), |window, cx| {
                cx.new(|cx| Page {
                    loader,
                    loading: false,
                    own,
                    input: cx.new(|cx| InputState::new(window, cx)),
                    list: cx.new(|cx| ListState::new(files(&log), window, cx)),
                    table: cx.new(|cx| TableState::new(files(&log), window, cx)),
                    log: log.clone(),
                })
            });
        let mut loading = Self {
            cx: VisualTestContext::from_window(window.into(), cx),
            page,
            log,
            _cx: std::marker::PhantomData,
        };
        loading.wait(0);
        loading
    }

    fn set(&mut self, is_loading: bool) {
        let page = self.page.clone();
        self.cx.update(|window, cx| {
            page.update(cx, |page, cx| {
                page.loading = is_loading;
                page.input
                    .update(cx, |input, cx| input.set_loading(is_loading, window, cx));
                page.list.update(cx, |list, cx| {
                    list.delegate_mut().loading = is_loading;
                    cx.notify();
                });
                page.table.update(cx, |table, cx| {
                    table.delegate_mut().loading = is_loading;
                    cx.notify();
                });
                cx.notify();
            })
        });
        self.wait(0);
    }

    fn wait(&mut self, ms: u64) {
        self.cx.executor().advance_clock(Duration::from_millis(ms));
        self.cx.run_until_parked();
    }

    fn is_shown(&mut self) -> bool {
        self.cx.debug_bounds("spinner").is_some() || self.cx.debug_bounds("skeleton").is_some()
    }

    fn click(&mut self, position: Point<Pixels>) {
        self.cx.simulate_click(position, Default::default());
        self.wait(0);
    }
}

const LOADERS: [Loader; 6] = [
    Loader::Button,
    Loader::Input,
    Loader::Spinner,
    Loader::Skeleton,
    Loader::List,
    Loader::Table,
];

#[sitka_gpui::test]
fn quick_work_shows_nothing(cx: &mut TestAppContext) {
    for loader in LOADERS {
        let mut page = Loading::open(cx, loader, Setting::Inherit);
        page.set(true);
        assert!(!page.is_shown(), "{loader:?}, at once");
        page.wait(199);
        assert!(!page.is_shown(), "{loader:?}, after 199 ms");
        page.set(false);
        page.wait(1000);
        assert!(!page.is_shown(), "{loader:?}, later");
    }
}

#[sitka_gpui::test]
fn a_spinner_that_shows_stays_for_a_moment(cx: &mut TestAppContext) {
    for loader in LOADERS {
        let mut page = Loading::open(cx, loader, Setting::Inherit);
        page.set(true);
        page.wait(200);
        assert!(page.is_shown(), "{loader:?}, after 200 ms");
        page.wait(40);
        page.set(false);
        // A spinner that the application removes is gone, and rows show as soon as they're there.
        let stays = matches!(loader, Loader::Button | Loader::Input);
        assert_eq!(page.is_shown(), stays, "{loader:?}, when the work ends");
        page.wait(259);
        assert_eq!(page.is_shown(), stays, "{loader:?}, after 299 ms");
        page.wait(1);
        assert!(!page.is_shown(), "{loader:?}, after 300 ms");
    }
}

/// With the setting off, the spinner is there exactly while the work goes on.
#[sitka_gpui::test]
fn an_application_can_show_that_it_loads_at_once(cx: &mut TestAppContext) {
    for loader in LOADERS {
        let mut page = Loading::open(cx, loader, Setting::Inherit);
        page.cx
            .update(|_, cx| Behavior::global_mut(cx).loading_delay = false.into());
        page.set(true);
        assert!(page.is_shown(), "{loader:?}");
        page.wait(5);
        page.set(false);
        assert!(!page.is_shown(), "{loader:?}");
    }
}

#[sitka_gpui::test]
fn a_component_can_wait_longer_before_it_shows_that_it_loads(cx: &mut TestAppContext) {
    for loader in LOADERS {
        let own = LoadingDelay::new().show_after(Duration::from_millis(500));
        let mut page = Loading::open(cx, loader, own.into());
        page.cx
            .update(|_, cx| Behavior::global_mut(cx).loading_delay = false.into());
        page.set(true);
        page.wait(499);
        assert!(!page.is_shown(), "{loader:?}, after 499 ms");
        page.wait(1);
        assert!(page.is_shown(), "{loader:?}, after 500 ms");
    }
}

#[sitka_gpui::test]
fn a_loading_button_ignores_presses_until_the_work_ends(cx: &mut TestAppContext) {
    let mut page = Loading::open(cx, Loader::Button, Setting::Inherit);
    let button = point(px(30.), px(15.));
    page.click(button);
    assert_eq!(page.log.borrow().len(), 1);
    page.set(true);
    page.click(button);
    page.wait(250);
    page.click(button);
    assert_eq!(page.log.borrow().len(), 1);
    // The spinner is still there, but the button works again.
    page.set(false);
    assert!(page.is_shown());
    page.click(button);
    assert_eq!(page.log.borrow().len(), 2);
}

/// Until the skeleton shows, a list keeps its rows, and they do nothing.
#[sitka_gpui::test]
fn a_loading_list_keeps_its_rows_for_a_moment(cx: &mut TestAppContext) {
    let mut page = Loading::open(cx, Loader::List, Setting::Inherit);
    let row = point(px(30.), px(15.));
    page.click(row);
    assert_eq!(*page.log.borrow(), [0]);
    page.set(true);
    assert!(
        page.cx
            .update(|window, _| window.try_find("empty").is_none())
    );
    page.click(row);
    page.cx.simulate_keystrokes("enter");
    assert_eq!(*page.log.borrow(), [0]);
    page.set(false);
    page.click(row);
    assert_eq!(*page.log.borrow(), [0, 0]);

    // An empty list doesn't say that there's nothing while it loads.
    let list = page.page.read_with(&page.cx, |page, _| page.list.clone());
    list.update(&mut page.cx, |list, _| list.delegate_mut().rows = 0);
    page.set(true);
    let is_empty = |page: &mut Loading| page.cx.update(|window, _| window.try_find("empty"));
    assert!(is_empty(&mut page).is_none());
    page.set(false);
    assert!(is_empty(&mut page).is_some());
}

/// Progress bars that come up loading stay out of sight at first. The ones that were there keep
/// their place.
#[sitka_gpui::test]
fn progress_that_comes_up_loading_waits_out_of_sight(cx: &mut TestAppContext) {
    struct Bars {
        loading: bool,
        late: bool,
    }
    impl Render for Bars {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(Progress::new("bar").value(40.).loading(self.loading))
                .child(
                    ProgressCircle::new("circle")
                        .value(40.)
                        .loading(self.loading),
                )
                .when(self.late, |this| {
                    this.child(Progress::new("late-bar").loading(self.loading))
                        .child(ProgressCircle::new("late-circle").loading(self.loading))
                })
        }
    }
    cx.update(sitka_gpui::init);
    let (window, bars) = common::open_window(cx, Some(size(px(400.), px(300.))), |_, cx| {
        cx.new(|_| Bars {
            loading: false,
            late: false,
        })
    });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let visible = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, _| {
            ["bar", "circle", "late-bar", "late-circle"].map(|id| window.find(id).visible())
        })
    };
    bars.update(&mut cx, |bars, cx| {
        (bars.loading, bars.late) = (true, true);
        cx.notify();
    });
    assert_eq!(visible(&mut cx), [true, true, false, false]);
    cx.executor().advance_clock(Duration::from_millis(200));
    assert_eq!(visible(&mut cx), [true; 4]);
}

/// Two spinners in one place share the time they wait. One that shows at once doesn't take it from the
/// other.
#[sitka_gpui::test]
fn a_spinner_without_a_delay_leaves_another_one_alone(cx: &mut TestAppContext) {
    struct Spinners;
    impl Render for Spinners {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .child(div().child(Skeleton::new().loading_delay(false)))
                .child(div().child(Spinner::new()))
        }
    }
    cx.update(sitka_gpui::init);
    let (window, view) = common::open_window(cx, Some(size(px(400.), px(300.))), |_, cx| {
        cx.new(|_| Spinners)
    });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    for _ in 0..13 {
        assert!(cx.debug_bounds("skeleton").is_some());
        assert!(cx.debug_bounds("spinner").is_none());
        cx.executor().advance_clock(Duration::from_millis(15));
        view.update(&mut cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }
    cx.executor().advance_clock(Duration::from_millis(5));
    cx.run_until_parked();
    assert!(cx.debug_bounds("spinner").is_some());
}

/// No number that an application gives makes a component panic.
#[sitka_gpui::test]
fn odd_loading_delays_do_no_harm(cx: &mut TestAppContext) {
    for (show_after, stay_for, shows, stays) in [
        (Duration::ZERO, Duration::ZERO, true, false),
        (Duration::ZERO, Duration::MAX, true, true),
        (Duration::MAX, Duration::ZERO, false, false),
    ] {
        let own = LoadingDelay::new()
            .show_after(show_after)
            .stay_for(stay_for);
        let mut page = Loading::open(cx, Loader::Button, own.into());
        page.set(true);
        page.wait(1000);
        assert_eq!(page.is_shown(), shows);
        page.set(false);
        page.wait(1000);
        assert_eq!(page.is_shown(), stays);
    }
}
