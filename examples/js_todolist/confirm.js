// The list asks for confirmation before discarding work.
//
// An element belongs to the render pass that built it, but a dialog outlives
// the call that opened it. This function returns a new element each time the
// dialog draws. It uses values captured by the caller instead of a view class
// with a `props` object.

import { v_flex, h_flex } from "gpui-base";
import { SPACE, button, label, muted } from "./ui.js";

/**
 * @param {number} count
 * @param {import("sitka-gpui").Context} cx
 * @param {(cx: import("sitka-gpui").Context) => void} onConfirm
 */
export default (count, cx, onConfirm) => () =>
  v_flex()
    .w(360)
    .gap(SPACE.md)
    .child(label(`Delete ${count} completed ${count === 1 ? "item" : "items"}?`, cx))
    .child(muted("This cannot be undone.", cx))
    .child(
      h_flex()
        .justify_end()
        .gap(SPACE.sm)
        .pt(SPACE.sm)
        .child(button("cancel", "Cancel", () => window.close_dialog(), cx, { variant: "ghost" }))
        .child(
          button(
            "confirm",
            "Delete",
            (_event, cx) => {
              onConfirm(cx);
              window.close_dialog();
            },
            cx,
            { variant: "primary" },
          ),
        ),
    );
