use gpui::{Pixels, px};

/// A panel that shows, as a handle finds it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Room {
    pub(super) size: Pixels,
    pub(super) least: Pixels,
    pub(super) most: Pixels,
}

/// Moves the handle in front of the panel `handle`, and returns the new sizes. The panel that it moves away
/// from grows. The ones on the other side give way, the nearest first, and each no further than its least size.
pub(super) fn move_handle(panels: &[Room], handle: usize, by: Pixels) -> Vec<Pixels> {
    let mut sizes: Vec<_> = panels.iter().map(|panel| panel.size).collect();
    let (before, after) = (0..handle, handle..panels.len());
    let (grows, mut give): (usize, Box<dyn Iterator<Item = usize>>) = match by > px(0.) {
        true => (handle - 1, Box::new(after)),
        false => (handle, Box::new(before.rev())),
    };
    let room = (panels[grows].most - panels[grows].size).max(px(0.));
    let mut wanted = by.abs().min(room);
    while wanted > px(0.)
        && let Some(ix) = give.next()
    {
        let given = (sizes[ix] - panels[ix].least).max(px(0.)).min(wanted);
        sizes[ix] -= given;
        sizes[grows] += given;
        wanted -= given;
    }
    sizes
}

/// Where the handle is, and the ends of its way, in percent of all panels.
pub(super) fn reach(panels: &[Room], handle: usize) -> [f64; 3] {
    let sum = |sizes: &[Pixels]| sizes.iter().copied().sum::<Pixels>().as_f32() as f64;
    let sizes: Vec<_> = panels.iter().map(|panel| panel.size).collect();
    let all = sum(&sizes);
    let far = sizes.iter().copied().sum::<Pixels>();
    [px(0.), -far, far].map(|by| {
        let before = sum(&move_handle(panels, handle, by)[..handle]);
        if all > 0. { before / all * 100. } else { 0. }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(size: f32) -> Room {
        between(size, 100., f32::MAX)
    }

    fn between(size: f32, least: f32, most: f32) -> Room {
        Room {
            size: px(size),
            least: px(least),
            most: px(most),
        }
    }

    fn moved(by: f32, handle: usize, panels: &[Room]) -> Vec<f32> {
        let sizes = move_handle(panels, handle, px(by));
        sizes.into_iter().map(|size| size.as_f32()).collect()
    }

    #[test]
    fn a_handle_takes_from_the_next_panel_and_then_from_the_ones_behind_it() {
        let panels = [panel(120.), panel(200.), panel(150.)];
        assert_eq!(moved(30., 1, &panels), [150., 170., 150.]);
        assert_eq!(moved(120., 1, &panels), [240., 100., 130.]);
        let panels = [panel(130.), panel(150.), panel(120.)];
        assert_eq!(moved(-70., 2, &panels), [110., 100., 190.]);
        assert_eq!(moved(0., 1, &panels), [130., 150., 120.]);
    }

    #[test]
    fn a_handle_stops_where_a_panel_has_its_least_or_most_size() {
        let panels = [panel(120.), panel(200.), panel(150.)];
        assert_eq!(moved(900., 1, &panels), [270., 100., 100.]);
        assert_eq!(moved(-900., 1, &panels), [100., 220., 150.]);
        let panels = [between(120., 100., 200.), panel(300.)];
        assert_eq!(moved(900., 1, &panels), [200., 220.]);
        let panels = [panel(300.), between(100., 100., 140.)];
        assert_eq!(moved(-90., 1, &panels), [260., 140.]);
        // The window is too narrow for both.
        assert_eq!(moved(50., 1, &[panel(80.), panel(90.)]), [80., 90.]);
    }

    #[test]
    fn the_ends_of_a_handles_way() {
        assert_eq!(reach(&[panel(100.), panel(300.)], 1), [25., 25., 75.]);
        let panels = [panel(100.), panel(100.), panel(200.)];
        assert_eq!(reach(&panels, 2), [50., 50., 75.]);
        assert_eq!(reach(&[panel(0.), panel(0.)], 1), [0., 0., 0.]);
    }
}
