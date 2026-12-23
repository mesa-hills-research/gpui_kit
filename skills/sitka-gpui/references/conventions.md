# Component-family conventions

Use these conventions to choose a Rust GPUI Component API, then check the component's documentation. For JavaScript, consult the host's generated catalog. A Rust method doesn't necessarily have a JavaScript binding.

## Choose the family

| Task | Family and constructor | State owner | Event or composition |
| --- | --- | --- | --- |
| Execute a command | `Button::new("save")` | Application owns the operation | `on_click` receives a click event |
| Change a boolean | `Checkbox::new("remember")`, `Switch::new("enabled")`, `Radio::new("choice")` | Application supplies `checked(bool)` | `on_change` receives the requested `&bool` |
| Choose one radio option | `RadioGroup::new("delivery")` | Application supplies `selected_index(Option<usize>)` | `on_change` receives the requested `&usize` |
| Edit retained text | `Input::new(&self.input)` | View retains `Entity<InputState>` | Keep the subscription to handle `InputEvent` |
| Lay out fields | `Form::new()` | Children retain their own state | `child(Field)`, `columns`, `label_layout`, `footer` |
| Supply a compound part | `Field::new()`, `Tab::new()` | Containing component owns placement/selection | Read the parent's accepted child type |

Each family's constructors reflect who owns the state. Don't assume that every `new` takes an ID or every `child` accepts an arbitrary element. Keep domain IDs stable when controls change order. If a selection API uses positions, map them to domain IDs in the application as needed.

## Value changes and commands

For Checkbox, Switch, Radio, and RadioGroup, use the same owner-update pattern:

```rust
Switch::new("enabled")
    .checked(self.enabled)
    .on_change(cx.listener(|this, next, _, cx| {
        this.enabled = *next;
        cx.notify();
    }))
```

`Checkbox` and `Radio` take the same boolean callback as `Switch`. Activating a `Radio` selects an option rather than toggling a switch. `RadioGroup` passes an index, so store `Some(*next)` instead.

`on_change` requests a new value. The application updates its own model. On all four controls, `on_click` remains an alias for compatibility. Both names set the same handler, so the last call wins.

For commands, use `Button::on_click`. Retained controls such as `Input` keep their event and subscription API. The state entity owns changes across renders.

## Form layout

| Decision | API | Default |
| --- | --- | --- |
| Label above or beside its control | `label_layout(Axis::Vertical / Horizontal)` | Above |
| Number of field columns | `columns(count)` | One |
| A field spanning several columns | `Field::col_span(count)` | One |
| Commands after the fields | `footer(element)` | No footer |

`Form::horizontal()` and `h_form()` put labels beside controls. They don't arrange all fields in one row. You can still use `Form::vertical()`, `v_form()`, and `layout(Axis)`.

```rust
Form::new()
    .label_layout(Axis::Horizontal)
    .columns(2)
    .child(Field::new().label("Name").child(Input::new(&self.name)))
    .child(Field::new().label("Email").child(Input::new(&self.email)))
    .footer(Button::new("save").label("Save"))
```

The footer spans all columns and aligns to the trailing edge. For several buttons, pass a single row with a common gap. The footer only handles layout, so attach the save action to the Button.

The application handles submission, validation, responsive breakpoints, and persistence. Choose the column count for the available width. Keep each description with its `Field` so it follows the field's alignment.

## Import capabilities explicitly

Import components from their own modules. For methods provided by extension traits, import the trait and check that the component implements it:

| Trait | Use |
| --- | --- |
| `ButtonVariants` | Button variants |
| `Sizable` | Size tiers |
| `Disableable` | Disabled state |
| `ActiveTheme` | Theme access |
| `WindowExt` | Window overlays |

The [complete application recipe](recipes.md) shows imports, retained state, initialization, `Root`, and overlay layers. For a narrow task, read the component page and the relevant sections of the coding and design guides. You don't need to read the entire catalog.

## Check the pattern on another component

When applying a pattern to another member of the family, check that the code compiles, the handler receives the requested value, the controlled state survives a redraw, and the disabled control behaves correctly. For `Form`, check label orientation separately from the column count. Keep the footer outside individual grid cells.

In this repository, `cargo test -p sitka-gpui-recipes` compiles the example as an external application and runs its interaction tests. `script/check-ai rust` tests events and compatibility across the control family and checks Form geometry. These deterministic checks don't measure how often AI gets the code right on the first try.
