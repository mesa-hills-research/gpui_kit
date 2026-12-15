use std::collections::HashMap;

use super::layout::PanelId;

/// Tracks what each panel was last told about its active state, so a group
/// emits exactly one notification per real edge.
///
/// `Panel::set_active` reports the final change in a tab group's active panel
/// at frame end. Delivery takes place on the next tick. Each change gets one
/// notification. Repeated values and a switch away and back in one frame
/// produce none.
///
/// Removal calls `Panel::on_removed` instead of `set_active(false)`. A hidden
/// panel in the active slot still receives `true` even when the group displays
/// the first visible panel instead.
///
/// Only `TabGroup` tracks this state. The skin in `crates/component` draws tab
/// bars without keeping a second map.
#[derive(Default)]
pub(crate) struct ActiveTracker {
    notified: HashMap<PanelId, bool>,
    sync_scheduled: bool,
}

impl ActiveTracker {
    /// Compare the group's membership and displayed panel with the last
    /// notification to each panel. Return only changes.
    ///
    /// `displayed` can activate at most one panel. Collect deactivations
    /// separately and deliver them before that activation rather than relying
    /// on a sort key. That way no panel sees two active panels in the group at
    /// once.
    ///
    /// When set, `displayed` should name a member of `panels`. A stale ID won't
    /// match any panel in `should_be_active`, so it behaves as if the group
    /// displayed none. This avoids a panic on stale state. Callers shouldn't
    /// rely on that fallback.
    pub(crate) fn reconcile(
        &mut self,
        panels: &[PanelId],
        displayed: Option<PanelId>,
    ) -> Vec<(PanelId, bool)> {
        // A panel that left the group is forgotten, not deactivated.
        self.notified.retain(|panel, _| panels.contains(panel));

        let mut deactivations = Vec::new();
        let mut activation = None;

        for panel in panels {
            let should_be_active = displayed == Some(*panel);
            let was_active = self.notified.get(panel).copied();
            if was_active == Some(should_be_active) {
                continue;
            }
            if !should_be_active && was_active.is_none() {
                // Never announce `false` to a panel that was never told `true`.
                self.notified.insert(*panel, false);
                continue;
            }

            self.notified.insert(*panel, should_be_active);
            if should_be_active {
                debug_assert!(
                    activation.is_none(),
                    "`displayed` names at most one panel, so at most one activation per reconcile"
                );
                activation = Some((*panel, true));
            } else {
                deactivations.push((*panel, false));
            }
        }

        deactivations.extend(activation);
        deactivations
    }

    /// Record what a panel was last told, without emitting anything. Used
    /// when a panel moves between groups while displayed, so the move does
    /// not look like an edge to the destination group.
    pub(crate) fn seed(&mut self, panel: PanelId, active: bool) {
        self.notified.insert(panel, active);
    }

    /// Return the last state reported to `panel`, if any, without changing it.
    /// Before moving a panel, read its state here and pass it to [`Self::seed`]
    /// on the destination tracker. The source tracker prunes the entry on its
    /// next `reconcile`, so no separate removal is needed.
    pub(crate) fn last_notified(&self, panel: PanelId) -> Option<bool> {
        self.notified.get(&panel).copied()
    }

    #[cfg(test)]
    pub(crate) fn tracks(&self, panel: PanelId) -> bool {
        self.notified.contains_key(&panel)
    }

    /// Whether to schedule a sync. The caller defers `reconcile` until frame
    /// end so each panel receives only its final state change.
    pub(crate) fn schedule_sync(&mut self) -> bool {
        let needed = !self.sync_scheduled;
        self.sync_scheduled = true;
        needed
    }

    /// Marks the deferred sync as delivered, so a future change schedules a
    /// new one. Callers should invoke this alongside `reconcile` (typically
    /// just before it) when the scheduled sync runs.
    pub(crate) fn sync_finished(&mut self) {
        self.sync_scheduled = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(n: u64) -> PanelId {
        PanelId::from_u64(n)
    }

    #[test]
    fn the_first_reconcile_announces_the_displayed_panel_only() {
        let mut tracker = ActiveTracker::default();
        let changes = tracker.reconcile(&[panel(1), panel(2)], Some(panel(1)));

        assert_eq!(changes, vec![(panel(1), true)]);
    }

    #[test]
    fn switching_reports_the_old_panel_false_then_the_new_panel_true() {
        let mut tracker = ActiveTracker::default();
        tracker.reconcile(&[panel(1), panel(2)], Some(panel(1)));

        let changes = tracker.reconcile(&[panel(1), panel(2)], Some(panel(2)));

        assert_eq!(changes, vec![(panel(1), false), (panel(2), true)]);
    }

    #[test]
    fn reselecting_the_displayed_panel_is_silent() {
        let mut tracker = ActiveTracker::default();
        tracker.reconcile(&[panel(1)], Some(panel(1)));

        assert!(tracker.reconcile(&[panel(1)], Some(panel(1))).is_empty());
    }

    #[test]
    fn a_removed_panel_is_forgotten_rather_than_told_false() {
        let mut tracker = ActiveTracker::default();
        tracker.reconcile(&[panel(1), panel(2)], Some(panel(1)));

        let changes = tracker.reconcile(&[panel(2)], Some(panel(2)));

        assert_eq!(
            changes,
            vec![(panel(2), true)],
            "panel 1 left the group; on_removed is its deactivation signal"
        );
        assert!(!tracker.tracks(panel(1)));
    }

    #[test]
    fn seeding_a_moved_panel_prevents_a_spurious_reactivation() {
        let mut tracker = ActiveTracker::default();
        tracker.seed(panel(1), true);

        assert!(
            tracker.reconcile(&[panel(1)], Some(panel(1))).is_empty(),
            "a panel dragged in while displayed must not be told true twice"
        );
    }

    #[test]
    fn no_panel_displayed_deactivates_the_previous_one() {
        let mut tracker = ActiveTracker::default();
        tracker.reconcile(&[panel(1)], Some(panel(1)));

        let changes = tracker.reconcile(&[panel(1)], None);

        assert_eq!(changes, vec![(panel(1), false)]);
    }

    #[test]
    fn last_notified_reads_a_panels_state_for_handoff_to_another_tracker() {
        // When dragging the displayed panel between groups, pass its last
        // notified state to the destination tracker through `seed`.
        let mut source = ActiveTracker::default();
        source.reconcile(&[panel(1), panel(2)], Some(panel(1)));

        assert_eq!(source.last_notified(panel(1)), Some(true));
        assert_eq!(source.last_notified(panel(2)), Some(false));
        assert_eq!(
            source.last_notified(panel(3)),
            None,
            "a panel never reconciled has no recorded state"
        );

        let mut destination = ActiveTracker::default();
        destination.seed(panel(1), source.last_notified(panel(1)).unwrap());

        assert!(
            destination
                .reconcile(&[panel(1)], Some(panel(1)))
                .is_empty(),
            "seeded from the source's last_notified value, the move must not look like a fresh edge"
        );
    }
}
