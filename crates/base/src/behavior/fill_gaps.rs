use super::RowSpan;

super::switch! {
    /// Whether every place in a list belongs to a row.
    ///
    /// The space between two rows is split between them, and the padding at the edges goes to the
    /// nearest row. Separators, labels, and disabled rows take their share and choose nothing. When
    /// it's off, the space belongs to no row, so the highlight goes out there and a click does
    /// nothing.
    pub struct FillGaps;
}

/// Returns the index of the row that a place along a list belongs to. A place halfway between two
/// rows belongs to the one after it.
#[doc(hidden)]
pub fn row_near(rows: impl IntoIterator<Item = RowSpan>, place: f64) -> Option<usize> {
    let mut rows = rows.into_iter().enumerate();
    let (mut near, mut last) = rows.next()?;
    for (ix, row) in rows {
        if place < (last.end + row.start) / 2. {
            break;
        }
        (near, last) = (ix, row);
    }
    Some(near)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::paths;
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct File {
        menu: Rect,
        rows: Vec<Rect>,
    }

    #[derive(Clone, Copy, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    }

    #[derive(Deserialize)]
    struct Step {
        #[serde(rename = "move")]
        to: Place,
    }

    #[derive(Deserialize)]
    struct Place {
        x: f64,
        y: f64,
    }

    #[test]
    fn paths() {
        paths::play(
            "fill-gaps",
            |file: File| file,
            |File { menu, rows }, Step { to }| {
                let is_inside = (menu.x..menu.x + menu.width).contains(&to.x)
                    && (menu.y..menu.y + menu.height).contains(&to.y);
                let rows = rows.iter().map(|row| RowSpan {
                    start: row.y,
                    end: row.y + row.height,
                });
                json!({ "row": is_inside.then(|| row_near(rows, to.y)).flatten() })
            },
        );
    }
}
