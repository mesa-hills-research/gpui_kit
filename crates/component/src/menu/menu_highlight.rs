//! Decides which row of a menu is highlighted as the pointer moves.
//!
//! A highlighted row's submenu is open, so the highlight also says which submenu to keep. The way
//! to an open submenu crosses other rows. While the pointer heads for the submenu, the highlight
//! stays where it is. A pointer that goes straight down, turns away, or stops takes the highlight
//! to the row under it.
//!
//! Each open menu has a [`MenuHighlight`] of its own. This file uses no GPUI types and no
//! arithmetic beyond `+`, `-`, `*`, `/`, and comparison of doubles, so a port to JavaScript gives the
//! same answers. `tests/submenu-paths` holds pointer paths that every port runs, with the rule
//! written out in its README.

use gpui_base::behavior::{RowSpan, row_near};

/// How far the pointer has to travel to show a direction, in logical pixels. Pointer positions are
/// often whole pixels, and hands tremble. Over a shorter distance, either can make a steady diagonal
/// look steeper than [`STEEPEST`]. Over a longer one, a pointer that turns takes longer to show it.
const TRAVEL: f64 = 12.;

/// The most pixels a move can go up or down for each pixel towards the submenu. A steeper move,
/// within 18° of vertical, is a move along the menu's rows.
const STEEPEST: f64 = 3.;

/// The numbers of the rule that an application can change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cone {
    /// How long the pointer has to stay within [`TRAVEL`] of one place to count as stopped, in
    /// milliseconds.
    pub(super) stop_delay: f64,
    /// How far past the submenu's top and bottom corners the pointer may aim, in logical pixels.
    pub(super) reach: f64,
}

/// A place in window coordinates, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Point {
    pub(super) x: f64,
    pub(super) y: f64,
}

impl Point {
    /// Whether `other` is at least [`TRAVEL`] away.
    fn is_away_from(self, other: Point) -> bool {
        let (x, y) = (self.x - other.x, self.y - other.y);
        x * x + y * y >= TRAVEL * TRAVEL
    }
}

/// A rectangle in window coordinates, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Rect {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) width: f64,
    pub(super) height: f64,
}

impl Rect {
    pub(super) fn contains(&self, point: Point) -> bool {
        point.x >= self.x
            && point.x < self.x + self.width
            && point.y >= self.y
            && point.y < self.y + self.height
    }
}

/// A row of a menu. Separators, labels, and disabled items are rows too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Row {
    pub(super) rect: Rect,
    /// Whether the row opens a submenu.
    pub(super) submenu: bool,
}

/// Where a menu and its open submenu are.
#[derive(Clone, Copy, Debug)]
pub(super) struct Layout<'a> {
    pub(super) menu: Rect,
    /// The part of the menu where the space beside a row belongs to it. `None` leaves the space
    /// between the rows and around them to no row.
    pub(super) filled: Option<Rect>,
    pub(super) rows: &'a [Row],
    /// The highlighted row's submenu. `None` until it's laid out.
    pub(super) submenu: Option<Rect>,
}

impl Layout<'_> {
    pub(super) fn row_at(&self, point: Point) -> Option<usize> {
        let exact = self.rows.iter().position(|row| row.rect.contains(point));
        exact.or_else(|| {
            self.filled.filter(|filled| filled.contains(point))?;
            let rows = self.rows.iter().map(|row| RowSpan {
                start: row.rect.y,
                end: row.rect.y + row.rect.height,
            });
            row_near(rows, point.y)
        })
    }

    fn has_submenu(&self, row: Option<usize>) -> bool {
        row.and_then(|ix| self.rows.get(ix))
            .is_some_and(|row| row.submenu)
    }

    /// Whether the open submenu is to the right of the menu, or partly over its right half.
    fn opens_right(&self, submenu: Rect) -> bool {
        submenu.x + submenu.width / 2. >= self.menu.x + self.menu.width / 2.
    }

    /// Whether `point` is in the space between the menu and the open submenu beside it.
    fn is_before_submenu(&self, point: Point) -> bool {
        self.submenu.is_some_and(|submenu| {
            if self.opens_right(submenu) {
                point.x >= self.menu.x + self.menu.width && point.x < submenu.x
            } else {
                point.x >= submenu.x + submenu.width && point.x < self.menu.x
            }
        })
    }

    /// Whether a move from `from` to `to` heads for the open submenu. It does when it aims between
    /// the corners of the submenu's near edge, each moved out by `reach`, and isn't steeper than
    /// [`STEEPEST`].
    fn heads_for_submenu(&self, from: Point, to: Point, reach: f64) -> bool {
        let Some(submenu) = self.submenu else {
            return false;
        };
        let (across, to_edge) = if self.opens_right(submenu) {
            (to.x - from.x, submenu.x - from.x)
        } else {
            (from.x - to.x, from.x - (submenu.x + submenu.width))
        };
        let down = to.y - from.y;
        let to_top = submenu.y - reach - from.y;
        let to_bottom = submenu.y + submenu.height + reach - from.y;
        to_edge > 0.
            && down <= STEEPEST * across
            && -down <= STEEPEST * across
            && down * to_edge >= to_top * across
            && down * to_edge <= to_bottom * across
    }
}

/// A place the pointer has been.
#[derive(Clone, Copy, Debug)]
struct Visit {
    point: Point,
    /// When the pointer moved on, or the last time it was seen there.
    until: f64,
}

/// The highlight of one open menu.
///
/// Times are in milliseconds from any fixed start and never go back.
#[derive(Debug, Default)]
pub(super) struct MenuHighlight {
    /// `None` lets every row that the pointer crosses take the highlight.
    cone: Option<Cone>,
    row: Option<usize>,
    /// Where the pointer has been, oldest first. Empty when no pointer is known.
    path: Vec<Visit>,
    /// The row under the pointer.
    under: Option<usize>,
    /// Whether the pointer has been on a row since it came into the menu.
    reached_row: bool,
    /// While the pointer is off the highlighted row and its submenu is open, where the pointer
    /// last was that it has since stayed near, and since when.
    resting: Option<(Point, f64)>,
}

impl MenuHighlight {
    pub(super) fn set_cone(&mut self, cone: Option<Cone>) {
        self.cone = cone;
    }

    /// The highlighted row. If it has a submenu, that submenu is open.
    pub(super) fn row(&self) -> Option<usize> {
        self.row
    }

    /// When to call [`Self::wake`], if the pointer doesn't move before then.
    pub(super) fn wake_at(&self) -> Option<f64> {
        self.under?;
        let stop_delay = self.cone?.stop_delay;
        self.resting.map(|(_, since)| since + stop_delay)
    }

    /// Highlights the row under the pointer if the pointer has stopped. Returns whether it did.
    pub(super) fn wake(&mut self, time: f64) -> bool {
        if self.wake_at().is_none_or(|at| time < at) {
            return false;
        }
        self.row = self.under;
        self.resting = None;
        true
    }

    /// The mouse moved to `point`, which is in this menu and not in a submenu over it.
    pub(super) fn pointer_moved(&mut self, point: Point, time: f64, mut layout: Layout) {
        let Some(cone) = self.cone else {
            self.pointer_pressed(point, time, layout);
            return;
        };
        if self.wake(time) {
            // The submenu in `layout` belonged to the row that just lost the highlight.
            layout.submenu = None;
        }

        if let Some(last) = self.path.last_mut() {
            last.until = time;
        }
        let expired = self
            .path
            .iter()
            .take_while(|visit| visit.until < time - cone.stop_delay)
            .count();
        self.path.drain(..expired);
        let from = self
            .path
            .iter()
            .rev()
            .map(|visit| visit.point)
            .find(|from| point.is_away_from(*from));
        self.path.push(Visit { point, until: time });

        let left = std::mem::replace(&mut self.under, layout.row_at(point));
        if self.under == self.row || layout.submenu.is_none() || !self.reached_row {
            self.highlight_under(left, layout);
            return;
        }

        let (_, since) = match self.resting {
            Some(resting) if !point.is_away_from(resting.0) => resting,
            _ => *self.resting.insert((point, time)),
        };
        // Until the pointer has traveled far enough to show a direction, the highlight stays.
        let heading = from.is_none_or(|from| layout.heads_for_submenu(from, point, cone.reach));
        if self.under.is_some() && (!heading || time >= since + cone.stop_delay) {
            self.highlight_under(left, layout);
        }
    }

    /// The pointer went to `point`, which is outside this menu or in a submenu over it. On the way to
    /// the submenu, the pointer can cross a space between the two without leaving the menu.
    pub(super) fn pointer_moved_outside(&mut self, point: Point, time: f64, layout: Layout) {
        if layout.is_before_submenu(point) {
            self.pointer_moved(point, time, layout);
        } else {
            self.pointer_left(time, layout);
        }
    }

    /// A mouse button, a finger, or a pen went down at `point`. The row there takes the highlight
    /// at once.
    pub(super) fn pointer_pressed(&mut self, point: Point, time: f64, layout: Layout) {
        self.path.clear();
        self.path.push(Visit { point, until: time });
        let left = std::mem::replace(&mut self.under, layout.row_at(point));
        self.highlight_under(left, layout);
    }

    /// The rows moved, and the pointer is at `point`. A menu that scrolls does this. If another
    /// row is now under the pointer, it takes the highlight at once.
    pub(super) fn rows_moved(&mut self, point: Point, time: f64, layout: Layout) {
        if !self.path.is_empty() && layout.row_at(point) != self.under {
            self.pointer_pressed(point, time, layout);
        }
    }

    /// The pointer left the menu.
    pub(super) fn pointer_left(&mut self, time: f64, layout: Layout) {
        self.wake(time);
        self.path.clear();
        self.reached_row = false;
        let left = self.under.take();
        self.highlight_under(left, layout);
    }

    /// Highlights `row`, or no row, for the keyboard. The pointer doesn't count until it moves again.
    pub(super) fn select(&mut self, row: Option<usize>) {
        *self = Self {
            cone: self.cone,
            row,
            ..Self::default()
        };
    }

    /// Highlights the row under the pointer. If the pointer `left` the highlighted row and isn't on
    /// another, the row keeps the highlight only if it has a submenu.
    fn highlight_under(&mut self, left: Option<usize>, layout: Layout) {
        self.resting = None;
        if self.under.is_some() {
            self.row = self.under;
            self.reached_row = true;
        } else if left == self.row && !layout.has_submenu(self.row) {
            self.row = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_base::behavior::SubmenuCone;
    use serde::Deserialize;
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};

    fn folder() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/submenu-paths")
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct PathFile {
        version: u32,
        name: String,
        #[serde(rename = "source")]
        _source: Option<String>,
        #[serde(rename = "submenuCone", default = "default_cone")]
        cone: ConeData,
        #[serde(rename = "fillGaps", default)]
        fill_gaps: bool,
        menus: Vec<MenuData>,
        steps: Vec<Step>,
    }

    /// The setting as an application gives it. A missing number is the kit's.
    #[derive(Clone, Copy, Deserialize)]
    #[serde(untagged)]
    enum ConeData {
        On(bool),
        #[serde(rename_all = "camelCase")]
        Numbers {
            stop_delay: Option<f64>,
            reach: Option<f64>,
        },
    }

    fn default_cone() -> ConeData {
        ConeData::On(true)
    }

    impl From<ConeData> for Option<Cone> {
        fn from(cone: ConeData) -> Self {
            let (stop_delay, reach) = match cone {
                ConeData::On(false) => return None,
                ConeData::On(true) => (None, None),
                ConeData::Numbers { stop_delay, reach } => (stop_delay, reach),
            };
            let (kit_stop_delay, kit_reach) = SubmenuCone::new().numbers();
            Some(Cone {
                stop_delay: stop_delay.unwrap_or(kit_stop_delay.as_secs_f64() * 1000.),
                reach: reach.unwrap_or(kit_reach.into()),
            })
        }
    }

    #[derive(Clone, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct MenuData {
        id: String,
        rect: RectData,
        rows: Vec<RowData>,
    }

    #[derive(Clone, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct RowData {
        id: String,
        rect: RectData,
        submenu: Option<String>,
    }

    #[derive(Clone, Copy, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct RectData {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    }

    impl From<RectData> for Rect {
        fn from(rect: RectData) -> Self {
            Rect {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
            }
        }
    }

    #[derive(Clone, Copy, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct PointData {
        x: f64,
        y: f64,
    }

    impl From<PointData> for Point {
        fn from(point: PointData) -> Self {
            Point {
                x: point.x,
                y: point.y,
            }
        }
    }

    #[derive(Deserialize)]
    struct Step {
        at: f64,
        #[serde(flatten)]
        input: Input,
        expect: Option<serde_json::Map<String, Value>>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    enum Input {
        Move(PointData),
        Press(PointData),
        Leave(bool),
        Select(Vec<String>),
        Layout(Vec<MenuData>),
        Tick(bool),
    }

    /// The open menus of one path file, outermost first.
    struct Player {
        cone: Option<Cone>,
        fill_gaps: bool,
        menus: Vec<MenuData>,
        open: Vec<(String, MenuHighlight)>,
        pointer: Option<Point>,
    }

    impl Player {
        fn new(file: PathFile) -> Self {
            let first = file.menus[0].id.clone();
            let mut player = Self {
                cone: file.cone.into(),
                fill_gaps: file.fill_gaps,
                menus: file.menus,
                open: Vec::new(),
                pointer: None,
            };
            player.open_menu(first);
            player
        }

        fn open_menu(&mut self, id: String) {
            let mut highlight = MenuHighlight::default();
            highlight.set_cone(self.cone);
            self.open.push((id, highlight));
        }

        fn menu(&self, id: &str) -> &MenuData {
            self.menus
                .iter()
                .find(|menu| menu.id == id)
                .unwrap_or_else(|| panic!("no menu {id:?}"))
        }

        /// Runs `input` on the open menu at `depth`, then closes the submenus of a row that lost
        /// the highlight and opens the submenu of the row that took it.
        fn update(&mut self, depth: usize, input: impl FnOnce(&mut MenuHighlight, Layout)) {
            let menu = self.menu(&self.open[depth].0).clone();
            let rows: Vec<Row> = menu
                .rows
                .iter()
                .map(|row| Row {
                    rect: row.rect.into(),
                    submenu: row.submenu.is_some(),
                })
                .collect();
            let submenu = self.open.get(depth + 1);
            let submenu = submenu.map(|(id, _)| self.menu(id).rect.into());
            let highlight = &mut self.open[depth].1;
            let before = highlight.row();
            input(
                highlight,
                Layout {
                    menu: menu.rect.into(),
                    filled: self.fill_gaps.then(|| menu.rect.into()),
                    rows: &rows,
                    submenu,
                },
            );
            let after = highlight.row();
            if after != before {
                self.open.truncate(depth + 1);
                if let Some(submenu) = after.and_then(|ix| menu.rows[ix].submenu.clone()) {
                    self.open_menu(submenu);
                }
            }
        }

        /// The depth of the innermost open menu at `point`.
        fn menu_at(&self, point: Point) -> Option<usize> {
            self.open
                .iter()
                .rposition(|(id, _)| Rect::from(self.menu(id).rect).contains(point))
        }

        /// Runs `input` on every open menu, with its depth.
        fn update_all(&mut self, input: impl Fn(usize, &mut MenuHighlight, Layout)) {
            let mut depth = 0;
            while depth < self.open.len() {
                self.update(depth, |highlight, layout| input(depth, highlight, layout));
                depth += 1;
            }
        }

        fn select(&mut self, path: &[String]) {
            for (depth, id) in path.iter().enumerate() {
                let menu = self.menu(&self.open[depth].0);
                let row = menu.rows.iter().position(|row| row.id == *id);
                assert!(row.is_some(), "no row {id:?} in {:?}", menu.id);
                self.update(depth, |highlight, _| highlight.select(row));
            }
            if path.len() < self.open.len() {
                self.update(path.len(), |highlight, _| highlight.select(None));
            }
        }

        fn run(&mut self, step: &Step) {
            let at = step.at;
            match &step.input {
                Input::Move(point) => {
                    let point = (*point).into();
                    self.pointer = Some(point);
                    let inside = self.menu_at(point);
                    self.update_all(|depth, highlight, layout| {
                        if inside == Some(depth) {
                            highlight.pointer_moved(point, at, layout)
                        } else {
                            highlight.pointer_moved_outside(point, at, layout)
                        }
                    });
                }
                Input::Press(point) => {
                    let point = (*point).into();
                    self.pointer = Some(point);
                    let inside = self.menu_at(point);
                    self.update_all(|depth, highlight, layout| {
                        if inside == Some(depth) {
                            highlight.pointer_pressed(point, at, layout)
                        } else {
                            highlight.pointer_moved_outside(point, at, layout)
                        }
                    });
                }
                Input::Leave(leave) => {
                    assert!(leave);
                    self.pointer = None;
                    self.update_all(|_, highlight, layout| highlight.pointer_left(at, layout));
                }
                Input::Select(path) => self.select(path),
                Input::Layout(menus) => {
                    for menu in menus {
                        let ix = self.menus.iter().position(|old| old.id == menu.id);
                        self.menus[ix.expect("a known menu")] = menu.clone();
                    }
                    if let Some(point) = self.pointer
                        && let Some(depth) = self.menu_at(point)
                    {
                        self.update(depth, |highlight, layout| {
                            highlight.rows_moved(point, at, layout)
                        });
                    }
                }
                Input::Tick(tick) => {
                    assert!(tick);
                    self.update_all(|_, highlight, _| {
                        highlight.wake(at);
                    });
                }
            }
        }

        /// What the steps' `expect` describes.
        fn state(&self) -> Value {
            let highlight: Vec<&str> = self
                .open
                .iter()
                .map_while(|(id, highlight)| Some(self.menu(id).rows[highlight.row()?].id.as_str()))
                .collect();
            let wake_at = self
                .open
                .iter()
                .filter_map(|(_, highlight)| highlight.wake_at())
                .min_by(f64::total_cmp);
            json!({ "highlight": highlight, "wakeAt": wake_at })
        }
    }

    #[test]
    fn pointer_paths() {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(folder())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
                    && path.file_stem().is_some_and(|stem| stem != "constants")
            })
            .collect();
        paths.sort();
        assert!(!paths.is_empty());

        let mut failures = Vec::new();
        for path in paths {
            let file = path.file_name().unwrap().to_string_lossy().into_owned();
            let mut data: PathFile = serde_json::from_str(&std::fs::read_to_string(&path).unwrap())
                .unwrap_or_else(|error| panic!("{file}: {error}"));
            assert_eq!(data.version, 1, "{file}");
            let (name, steps) = (data.name.clone(), std::mem::take(&mut data.steps));
            let mut player = Player::new(data);
            for step in &steps {
                player.run(step);
                let state = player.state();
                for (key, expected) in step.expect.iter().flatten() {
                    // Numbers compare as doubles, so 364 and 364.0 are equal.
                    let equal = match (expected.as_f64(), state[key].as_f64()) {
                        (Some(expected), Some(actual)) => expected == actual,
                        _ => *expected == state[key],
                    };
                    if !equal {
                        failures.push(format!(
                            "{file} ({}) at {}: expected {key} {expected}, got {}",
                            name, step.at, state[key]
                        ));
                    }
                }
            }
        }
        assert!(failures.is_empty(), "\n{}", failures.join("\n"));
    }

    #[test]
    fn constants_match_the_shared_file() {
        let file = std::fs::read_to_string(folder().join("constants.json")).unwrap();
        let cone = Option::<Cone>::from(default_cone()).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&file).unwrap(),
            json!({
                "travel": TRAVEL,
                "stopDelay": cone.stop_delay,
                "reach": cone.reach,
                "steepest": STEEPEST,
            })
        );
    }
}
