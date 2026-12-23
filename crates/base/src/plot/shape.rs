use gpui::{Pixels, Point};

mod arc;
mod area;
mod bar;
mod line;
mod pie;
mod radial_line;
mod sankey;
mod stack;

pub use arc::{Arc, ArcData};
pub use area::Area;
pub use bar::{Bar, BarAlignment};
pub use line::Line;
pub use pie::Pie;
pub use radial_line::RadialLine;
pub use sankey::{
    Sankey, SankeyAlign, SankeyError, SankeyGraph, SankeyLink, SankeyLinkLayout, SankeyNodeLayout,
    SankeyValueScale, sankey_link_path,
};
pub use stack::{Stack, StackPoint, StackSeries};

/// The points between the gaps.
fn runs(points: &[Option<Point<Pixels>>]) -> impl Iterator<Item = Vec<Point<Pixels>>> {
    let runs = points.split(Option::is_none);
    let runs = runs.map(|run| run.iter().copied().flatten().collect::<Vec<_>>());
    runs.filter(|run| !run.is_empty())
}
