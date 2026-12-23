// The runtime generates `sitka-gpui.d.ts` for its own APIs, such as `div()`. The
// app defines its types here by hand. Call sites can use a type name instead of
// repeating `@typedef` blocks.

/** One item on the list, and the only shape storage round-trips. */
interface Todo {
  id: number;
  caption: string;
  done: boolean;
}

/** Which items the toolbar is showing. */
type Filter = "all" | "active" | "done";

/** The two treatments plus the two quiet ones. */
type Variant = "primary" | "secondary" | "ghost" | "danger";

interface ButtonOptions {
  variant?: Variant;
  disabled?: boolean;
  /** Drawn selected, for a filter that is the current one. */
  selected?: boolean;
  /** A name under `icons/`, drawn before the caption. */
  icon?: string;
}
