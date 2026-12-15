# Styling and Motion

## Scope

An application supplies the style for each semantic state. Base resolves the
styles before GPUI applies interaction styles. The application chooses which
properties to animate.

## Ownership

```text
GPUI
  detects hover, active, focus, and focus-visible state

gpui-base
  defines semantic component states
  resolves semantic-state style precedence
  provides generic value-transition and spring lifecycle

application or gpui-component
  owns all target styles
  owns variants and visual slots
  chooses animated properties and timing
```

Applications often control values like `checked`, `selected`, and `open`.
Base defines how a control responds to each value and resolves any optional
styles the caller supplies for that state. Defining a state doesn't give base
ownership of the value.

## GPUI Interaction Styles

Use GPUI's native modifiers for runtime pseudo-states:

```rust,ignore
element
    .hover(|style| style.bg(hover))
    .active(|style| style.bg(active))
    .focus(|style| style.border_color(focus))
    .focus_visible(|style| style.border_color(ring))
```

GPUI applies interaction styles in a fixed order. Register each modifier in
one place. Registering `hover` twice, for example, can trigger an assertion in
a debug build. GPUI's interaction refinements are private, so another crate
can't read or merge them. Base provides no separate selector API.

## Semantic-State Styles

Semantic states describe component values rather than pointer conditions.
They include checked, indeterminate, pressed, selected, and disabled. Focused
can also be a semantic state if the component treats it as a value.

Each control exposes only the states it can enter. For example, Button has no
checked style and Slider has no open style.

You can style a Checkbox like this:

```rust,ignore
Checkbox::new("terms")
    .checked(checked)
    .disabled(disabled)
    .border_1()
    .styles(|styles| {
        styles
            .checked(|style| style.bg(primary))
            .indeterminate(|style| style.bg(primary))
            .disabled(|style| style.opacity(0.5))
    })
```

`StateStyle` implements GPUI's `Styled` and `FluentBuilder` traits. State
closures use the usual style methods and helpers like `when`, `when_some`,
and `when_none` rather than a separate styling language.

## Style Precedence

Every base control resolves static and semantic styles in this order:

```text
instance style
→ active value states in the component's documented order
→ disabled
→ GPUI runtime interaction refinements
```

Each layer overrides only the fields it sets. A typical order for Checkbox
styles is:

```text
instance → checked → indeterminate → disabled
```

A normalized Checkbox can't be both checked and indeterminate. The shared
resolver applies the active state, if any, before the disabled style. Each
component defines the order it passes to the resolver. Changing the order of
closures in `.styles(...)` doesn't affect precedence.

### Preserving an application style in an active state

If a compatibility component needs an application style to override a semantic
state, apply it again inside the state closure:

```rust,ignore
Button::new("save")
    .bg(brand)
    .styles(|styles| {
        styles.disabled(|style| style.opacity(0.5).bg(brand))
    })
```

Base can't tell which fields in a `StyleRefinement` came from component
defaults and which the caller overrode.

### Disabled interaction appearance

Disabled controls ignore activation, but GPUI still applies hover and active
styles after semantic styles. Base can't remove those refinements. If a
disabled control should look the same on hover or press, register the
modifiers only when it's enabled:

```rust,ignore
.when(!disabled, |element| {
    element
        .hover(|style| style.bg(hover))
        .active(|style| style.bg(active))
})
```

## Root and Part Styling

The application styles the root and each part of a compound control
separately. A root's semantic styles don't propagate to arbitrary descendants.
Here are three roots and their parts:

```text
Checkbox / CheckboxIndicator
Switch / SwitchTrack / SwitchThumb
Slider / SliderTrack / SliderIndicator / SliderThumb
```

Construct each part directly and use the semantic states it exposes. Keep
geometry that doesn't depend on state in the ordinary builder chain. Set
colors, borders, fills, or opacity that vary by state in the relevant style
closure.

## Corner Radius

Use the theme for every corner an application component draws. Set
`Theme::radius` to zero to square off even circular and pill-shaped elements,
including avatars, badge dots, radio marks, slider thumbs, stepper indicators,
pill tabs, and progress bars. Large surfaces have a separate `radius_lg`
setting. Set that to zero too for square corners throughout the UI.

```text
Theme::radius            the general radius
Theme::radius_lg         dialogs, notifications, and other large surfaces
Theme::radius_full()     circle or pill (zero when `radius` is zero)
ThemeStyled::rounded_full_style(cx)   applies `radius_full()` to an element
```

Don't use fixed radii like `rounded_full()`, `rounded_md()`, or `rounded(px(6.))`.
They stay round when the theme radius is zero. For a tighter or looser curve,
scale the theme value with `radius.half()` or `radius * 2.`.

Base keeps a copy of the theme so it can paint scrollbars and resize handles
without `gpui-component`. Use `Theme::update` to edit the theme. Both
`Theme::update` and `Theme::change` refresh the copy. If you edit public
fields through `Theme::global_mut`, the scrollbar thumb keeps its previous
radius until you call `Theme::sync_base`.

Two exceptions apply:

- Honor explicit requests from the caller, including `Tag::rounded_full()`
  and `Avatar::rounded(px(20.))`.
- Scatter markers, pie slices, and chart data dots represent data. Their
  geometry is independent of the interface radius.

## Motion Ownership

The application or styled component chooses when to fade, slide, spring, or
resize a control. Ordinary semantic controls don't add these animations by
default.

Use a transition to animate a value toward a target:

```rust,ignore
let opacity = gpui_base::transition(
    ("dialog", "opacity"),
    if open { 1.0 } else { 0.0 },
    gpui_base::Transition::new(Duration::from_millis(160)),
    window,
    cx,
);
```

Base tracks the value by key, applies the delay, duration, and easing, and
requests animation frames. Both transitions and springs honor GPUI's
reduced-motion flag. At startup, `gpui_base::init` applies the operating
system's preference through `App::set_reduce_motion` unless the application
has changed the flag (see `reduce_motion`).

The transition manages only the value's lifecycle. The caller decides what
the value represents and applies it to opacity, color, geometry, or any
other property that supports interpolation.

Use a spring when the target can change before the animation finishes:

```rust,ignore
let left = gpui_base::spring(
    ("tab-indicator", "left"),
    selected_tab_left,
    gpui_base::Spring::new(Duration::from_millis(250))
        .with_damping(0.85)
        .with_epsilon(0.1),
    window,
    cx,
);
```

Both animations use keys and run independently of the frame rate. When the
target changes, a transition restarts its easing at the current position but
loses the current velocity. A spring preserves velocity as well.

Prefer a transition for motion that runs to completion. A spring works well
when a toast stack reflows as toasts arrive, an indicator follows rapid
selection changes, or the user toggles a panel in the middle of a slide.

Don't apply a spring to a value the pointer is moving during a drag. The
value would lag behind the cursor.
`Spring::with_travel(false)` keeps the stored position at the target so the
spring resumes where the user releases the pointer:

```rust,ignore
let position = spring(
    id,
    target,
    POSITION_SPRING.with_travel(!dragging),
    window,
    cx,
);
```

Suspending travel preserves the response, damping, and tolerance. Replacing
the spring during a drag would require copying or discarding those settings.
A zero response also moves straight to the target, like a transition with
zero duration. That's a limiting case. Use `with_travel` to suspend motion
explicitly.

`Spring::new(response)` approaches the target without overshooting. Keep this
default for opacity, measured height, and other values with fixed bounds. To
let a value pass the target and come back, set `with_damping` below `1.0`.

The response sets the approximate time to reach the target. Unlike a
transition's duration, it doesn't specify an end time. The spring can keep
moving the last fraction of a percent until it settles within tolerance.

Tolerance uses the target's units. The default suits a normalized `0..1`
range. For pixels, increase the tolerance so the spring stops once less than
a pixel of travel remains. That avoids extra frames with no visible change.

Some controls need to run animations themselves because they handle layout
or painting internally. Callers still choose the motion settings.

- `ToastStack` uses `ToastMotion` to coordinate measurement, overlap,
  expansion, and collapse. The caller chooses colors, typography, borders,
  and content.
- `Scrollbar` paints its own track and thumb, so callers can't directly set
  their opacity or offset. Base animates them during paint to avoid rendering
  the surrounding view again at each step. `ScrollbarMotion::default()` sets
  the enter, exit, and expand durations to zero, so an unstyled scrollbar
  appears and disappears without motion. All timing and the entrance effect
  come from the styled layer through `ScrollbarTheme::motion`. A zero
  duration applies the target immediately. Reduced motion and always-visible
  scrollbars use the same path.
- `TextView` paints streamed text glyph by glyph. Base tracks newly appended
  words and samples their fade. `TextViewMotion::default()` sets `stream_fade`
  and `stream_fade_stagger` to zero. The styled `TextView::stream_fade(true)`
  uses a 280 ms fade per word and starts successive words in a chunk 10 ms
  apart. These timings come from frame-by-frame measurements of claude.ai.
  Fades need to overlap as chunks arrive, so the view uses its own timing
  rather than one of the four UI transition tiers.

## Transition Identity

A transition ID identifies one independently animated value. Use a stable
element-like ID and a named channel when one component animates multiple values:

```rust,ignore
("checkbox", "indicator-opacity")
("checkbox", "indicator-scale")
```

Do not reuse one ID for different value types or unrelated component instances.
State is keyed within the current GPUI element-state scope.

## Target Changes and Reversal

The first render adopts the target immediately. If the target changes during
a transition, the next transition starts at the current sample rather than the
previous endpoint. Rapid toggles don't cause jumps. With reduced motion or a
zero duration, the transition returns the target immediately and updates the
stored value to match.

A spring starts at rest at the first target. When the target changes, it
keeps both position and velocity, so it slows down before reversing. Reduced
motion moves it straight to the target and clears the stored velocity.

## Supported Values

`transition` accepts values that implement `Interpolate`, `Clone`, and
`PartialEq` and satisfy `'static`. Types that implement the legacy
`animation::Lerp` trait get `Interpolate` automatically. You can implement
`Interpolate` for your own types if interpolation is meaningful and
deterministic.

Base can interpolate `Size<Pixels>`, `Bounds<Pixels>`, and `MotionTransform`.
Use `MotionTransform` to coordinate translation, scale, rotation, and opacity.
The caller decides how to paint the result.

`spring` accepts GPUI `SpringTarget` values. The trait maps a value to the
single scalar coordinate the spring integrates and converts the result back
to the output type. GPUI implements it for `f32`, `Pixels`, `Rems`, and `bool`.
A boolean target produces an `AnimationPhase` for interpolation between two
endpoints. For positions, bounds, and other values with multiple coordinates,
use one spring per coordinate.

## CSS-Aligned Timing and Keyframes

`Easing` supports CSS keyword curves, typed cubic Bézier curves, all CSS step
positions, and piecewise-linear stops. `Timing` adds a signed delay and a
finite or infinite iteration count. Playback can run in the normal, reverse,
alternate, or alternate-reverse direction. Both samplers are pure functions
of their inputs.

`Keyframes<T>` checks the endpoints and ordering once and stores the track in
shared storage. Sampling uses binary search to find the active segment. Each
segment can have its own easing.

`animate_keyframes` combines a track with `Timing` and keyed GPUI state. Use
`Discrete<T>` for values that switch rather than interpolate. `Stagger`
computes a delay per item without allocating a schedule.

All timing is derived from absolute elapsed time. Frame rate affects how many
samples are painted, not the value reached at a particular time.

## Presence and Measured Reveal

`Presence` tracks the enter, present, exit, and absent phases separately from
the caller's boolean. Each sample reports progress and whether to keep the
content mounted. Reentry during exit reverses from the current sample.

`MotionReveal` is a low-level custom element for vertical reveals. It lays
out the child at its natural height and reports that height multiplied by
the reveal progress to the parent. It clips painting and hit testing to the
visible region. Use `Collapsible::motion_id` in the styled layer to combine
`MotionReveal` with the theme's control spring. Without an ID, the content
still mounts and unmounts immediately.

## Sequencing

`Sequence` starts each transition when the previous one ends. A control can
overshoot and settle without a timer or separate keyed state for each step.
This toast fades in, holds for three seconds, and then fades out:

```rust,ignore
let opacity = gpui_base::Sequence::new(("toast", "opacity"), 0.0)
    .with_step(1.0, Transition::new(Duration::from_millis(160)))
    .with_step(0.0, Transition::new(Duration::from_millis(200)).delay(Duration::from_secs(3)))
    .sample(window, cx);

if opacity.is_finished() {
    // Dismiss the toast.
}
```

A sequence starts at `from` on the first frame you sample it and plays once
per key. To replay it, include a generation counter in the ID and increment
it in the application.

Each step ends at its start time plus its delay and duration. The next step
starts at that instant, even if the next frame arrives later. Frame rate
changes how many samples get painted, not the value at any given time. Steps
with zero duration finish in the frame that reaches them.

Each sample reports the value, current step index, and `MotionStatus`. A frame
that crosses a step boundary reports the next step's `Delayed` or `Running`
status. Only the last step can report `Finished`. The sequence requests frames
only while delayed or running. With reduced motion it adopts and stores the
last target immediately without requesting a frame.

The sequence captures each step's target and transition when that step begins.
Changing the current target or shortening the sequence past the current step
restarts playback at the first step from the value sampled at that instant.
You can change future steps before the sequence reaches them. Changing an
earlier step alone has no effect. To return to the starting value, play a
second sequence under a different key. A sequence can't reverse itself.

To stagger several sequences, use `Stagger` to set the first step's delay by
item index:

```rust,ignore
let stagger = Stagger::new(Duration::from_millis(40), StaggerOrigin::First);
let offset = Sequence::new(("row", index), px(12.))
    .with_step(px(-2.), Transition::new(Duration::from_millis(120)).delay(stagger.delay(index, count)))
    .with_step(px(0.), Transition::new(Duration::from_millis(80)))
    .sample(window, cx);
```

## Product Motion Tokens

`gpui_component::MotionTokens` defines four duration tiers, easing for entry,
exit, and movement, springs for controls and movement, and short and medium
travel distances. Styled controls use these tokens instead of local constants.
Applications that use base directly can choose a different motion policy.

## Sampling Budget

Sampling timing, easing, and keyframes in steady state requires no allocations.
The release benchmark samples batches of 1,000 values. It enforces a median
limit of 0.10 ms per batch for scalar timing and easing on the reference
machine. Run it with:

```bash
cargo bench -p mhr-gpui-kit-base --bench motion
```

At 120 Hz the application has about 8.33 ms per frame. Keeping sampling well
below 0.10 ms leaves nearly all that time for layout, paint, text, and
application work. Animating layout can still be expensive. Prefer opacity and
paint transforms when they give the same result.

## Legacy Element Animation

Use `motion::Transition` for application-owned target values in new
components. The presentation layer can choose the property to animate.
Existing code can still use `animation::Transition` for fade, slide, and size
effects. Qualify the type with its module to distinguish the two APIs.

## Design Invariants

1. Static semantic styling must not require retained animation state.
2. Base controls must remain usable without motion.
3. Base must not choose visual target values for application components.
4. GPUI native pseudo-states remain the only hover, active, and focus styling
   mechanism.
5. Semantic state precedence is fixed by the component, not builder call order.
6. Disabled is the last semantic layer.
7. Style typed parts explicitly. Base doesn't search arbitrary child trees to
   apply styles.
8. Generic transitions and springs honor reduced motion. At `init`, base
   applies the operating system's preference to GPUI's flag unless the
   application has changed it.
9. Derive corner radii from the theme rather than hard-coding them.
