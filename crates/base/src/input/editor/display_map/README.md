# Display Mapping System

The editor and input controls use display maps to convert text coordinates across soft wraps and code folds.

## Architecture

```
Buffer (Rope)              Logical text
    ↓
WrapMap                    Soft-wrapping (buffer_line ↔ wrap_row)
    ↓
FoldMap                    Fold projection (wrap_row ↔ display_row)
    ↓
DisplayMap                 Public facade (BufferPoint ↔ DisplayPoint)
```

## Coordinate Systems

| Type | Fields | Scope | Description |
|------|--------|-------|-------------|
| `BufferPoint` | `{ line, col }` | public | Logical line/column in Rope |
| `WrapPoint` | `{ row, col }` | internal | Visual row after soft-wrapping |
| `DisplayPoint` | `{ row, col }` | public | Final visible row after folding |

## Modules

### Public API for `DisplayMap`

- `buffer_pos_to_display_pos()` / `display_pos_to_buffer_pos()`
- `set_fold_candidates()`, `toggle_fold()`, `is_folded_at()`, `clear_folds()`
- `on_text_changed()`, `on_layout_changed()`, `set_font()`
- `adjust_folds_for_edit()` adjusts fold and candidate line numbers by the change in line count.
- `update_fold_candidates_for_edit()` extracts new candidates only in the edited region.

### Soft wrapping with `WrapMap`

`WrapMap` uses `TextWrapper` to map between buffer and wrap coordinates. A prefix sum cache gives O(1) line lookups.

### Fold projection with `FoldMap`

`FoldMap` sorts and merges runs of hidden wrap rows (`HiddenRows`). Each run stores the number of rows hidden by earlier runs in `hidden_before`. Rebuilding takes time proportional to the number of folds rather than the number of document rows. Both mapping directions use `partition_point` to search the runs by binary search.

Without active folds, `wrap_row == display_row` and the map stores no runs.

### Fold extraction

The `folding` module defines `FoldRange`. The component highlighter extracts ranges in `crates/component/src/highlighter/input_adapter.rs`:

- `extract_fold_ranges(tree)` traverses the entire tree on initial load only.
- `extract_fold_ranges_in_range(tree, byte_range)` handles edits and skips subtrees outside the range.
