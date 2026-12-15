---
title: Design Guides
description: Product and interaction design guidance for GPUI Kit applications
---

# Design Guides

Use this guide before choosing components or writing layout code. **Must**
marks a requirement for correctness or compatibility. Follow **should**
unless you have a specific reason to make an exception. **May** marks an
option. For individual methods, follow the component API documentation.

The rules reflect how `gpui-base` and GPUI Component work and how people use
desktop applications. Borrow open code, composition, and dependable defaults
from [shadcn/ui](https://ui.shadcn.com/docs), not a particular appearance.
When conventions conflict, preserve GPUI's lifecycle constraints and familiar
desktop interactions.

## Design thesis

Build native desktop interfaces that are quiet, precise, and easy to understand.
Use decoration to support the content, hierarchy, and interactions rather than
compete with them.

1. **Clarity before personality.** Make the primary task and next action clear
   before adding brand expression.
2. **Composition before invention.** Start with established components and
   compose them into product-specific workflows. Create a new primitive only
   when its behavior is genuinely new.
3. **Tokens before values.** Colors, radii, typography, and spacing should form
   a system. Avoid isolated literals that cannot respond to themes. See
   [Style](../../gpui-kit/references/gpui/layout-style.md) for GPUI's styling API.
4. **Desktop before web convention.** Preserve keyboard access, window chrome,
   menus, dense data views, resizable regions, and persistent navigation where
   the task benefits from them.
5. **State must be visible.** Hover, focus, selection, disabled, loading,
   validation, and destructive states need distinct and consistent treatment.
6. **Geometry explains containment.** Radii, insets, and boundaries should
   describe one coherent hierarchy, even where surfaces overlap.
7. **Feedback reflects reality.** Loading, tooltips, and motion should clarify
   a real state or transition, not add ceremony to an immediate action.

## Learning from Shadcn

Borrow these practices from Shadcn:

- Keep control of the application's top layer.
- Combine small, predictable parts into application components.
- Choose defaults that look consistent together.
- Keep code and composition easy for people and AI to follow.
- Separate behavior from styling.

In GPUI Kit, applications usually compose or wrap the published components.
Contributors put reusable behavior in `gpui-base` and styling in
`gpui-component` or the application.

Adapt web conventions to the desktop:

| Web habit | Native GPUI default |
| --- | --- |
| Pointing-hand cursor on every button | Arrow for controls, pointing hand for links |
| Page navigation as the main structure | Persistent windows, panes, sidebars, tabs, and menus |
| Browser focus and scrolling as a fallback | Explicit focus ownership and region-owned scrolling |
| Mobile-first single column | Resizable desktop shell with a defined minimum window size |
| Hover-revealed critical actions | Keyboard- and pointer-reachable actions that do not depend on hover |
| A row of hover-only icon buttons | A visible primary action plus `DropdownMenu` or `ContextMenu` for secondary commands |
| Link-styled text for application commands | `Button` (including `outline` or `ghost`) for commands. Reserve `Link` for URLs, web resources, or email addresses. |
| Large touch density everywhere | Medium density by default. Use compact layouts only when they help people work with data. |
| CSS overrides across descendants | Typed builders, semantic parts, and application composition |

## Start from the task

Before drawing a screen, write down the following:

- The user's primary task.
- The object being viewed or changed.
- The actions that must remain immediately available.
- The information required to make a decision.
- Empty, loading, error, offline, read-only, and permission-denied states.
- The keyboard path through the workflow.

Organize the window around those answers. Start with the objects the user
knows, such as documents, accounts, projects, messages, or settings. Don't
start from a dashboard grid, a component catalog, or the internal services.

Design the primary task before placing controls. Give it the space, prominence,
and detail it deserves. If results are the point of the application, don't
reduce them to a count, a corner icon, or a minor footer action while secondary
content fills the screen. Consider a summary region or card with a count,
representative results, their status, and a clear next action.

For each action, identify the visible object, its current state, the scope of
the action, and the result. Show these or make them clear from context before
adding the action. A backend capability alone doesn't justify a control. First
decide how the user will recognize the object it affects.

## Visual language

### Hierarchy

Prefer a small number of clear levels:

- The window or page title identifies the current object or workspace.
- Section titles separate meaningful regions.
- Body text presents the main content.
- Muted text adds secondary metadata and help.
- Labels identify controls and values.

Use size, weight, spacing, and separators before adding color or containers.
Avoid nesting cards. Most desktop regions need only a background, a hairline
boundary, and consistent spacing.

Review the whole feature with accent colors and decoration hidden. The reading
order, primary task, current selection, result summary, and next action should
still be clear. Check that the controls lead to one decision.

Give each area a single focus. Establish priority through structure and
proximity first. Use strong colors, badges, bold text, boxes, and alerts only
when they change what the user notices or does.

### Color and themes

Read colors from `cx.theme()` by semantic role:

| Tokens | Use |
| --- | --- |
| `background`, `foreground` | Main surface and text |
| `group_box`, `popover`, `sidebar`, and their foreground tokens | Corresponding surfaces and text |
| `muted`, `muted_foreground` | Supporting information |
| `primary` | Principal action or selection emphasis |
| `danger`, `warning`, `success`, `info` | Only the status each token names |
| `border`, `input`, and focus-ring tokens | Structure and interaction |

Don't use status colors as decoration or convey meaning by color alone.
Check every custom surface in light and dark themes and with custom theme
values. Don't assume black text on a white background.

Use `Badge` for a short state, count, or classification that people need to
scan quickly. Avoid badging every label, metadata field, filter, or section
title. Keep most badges neutral. Reserve colored variants for success,
warning, danger, or information. If a row needs several colors, check whether
the items need clearer grouping or priorities.

Keep raw hex, `rgb`, `rgba`, and `hsla` values out of application UI. If a
semantic role is missing, add it to the application's theme instead of using
a literal at the call site. Raw colors belong only in theme definitions or
in audited data or raster content where the color itself is data.

### Radius, spacing, and density

Use a finite radius scale, as with type and control sizes. Choose from the
theme's named tiers (`sm`, `md`, `lg`, `xl`, and larger surface tiers) instead
of inventing a radius for each element. Large containers may use a softer tier
than their controls. Use tighter tiers for compact controls and overlays.
On a rectangle, keep the radius visibly smaller than half the shorter side.
Reserve `radius_full()` for intentional circles and pills. Check that it
doesn't turn a tooltip into a capsule.

Nested surfaces should read as concentric shapes. Use
`inner radius ≈ max(0, outer radius − gap)` to choose the closest suitable
theme tier. The visible band should be even around the corner. Keep a small
minimum radius on rows and tiles so a wide gap doesn't square them off.
`nested_radius` uses 3 px, capped at half the outer radius. Add a named token
if the application often needs a value between two tiers.

Give a segmented control one outline. Match the end segments to the container's
inner corners and keep the middle segments square. Draw one divider per
boundary and keep the thickness consistent.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/radius-hierarchy-dark.svg">
  <img src="images/radius-hierarchy.svg" alt="In the chat composer, the inset surface, both buttons, and placeholder spacing change together. Red circles show the corners' shared center.">
</picture>

A radius must apply to the whole visible surface. Leave the corners transparent
so the surface behind shows through. Child backgrounds, selection fills, and
scrolling content must also follow the boundary. In GPUI,
do not assume a rounded parent clips its descendants. Give inner surfaces their
own radius or an appropriate clip, then inspect the composition against a
contrasting background in both themes. Preserve outward focus rings when
choosing a clip.

Use a small spacing scale consistently. Put a label closer to its control than
to another group. Leave more space between sections than between groups.
Prefer component sizes (`xsmall`, `small`, default medium, and `large`) to
one-off heights. Use compact variants for toolbars and dense data, not to fit
an unclear layout into less space.

The default spacing steps are roughly 2, 4, 8, 12, 16, 24, and 32 pixels.
Type sizes are about 12, 14, 16, 18, and 20 pixels. Use the relative sizes,
not these literals. GPUI Component's global `Theme` returns the default
`SpacingTokens` scale. `Theme::apply_semantic_tokens` saves custom colors and
radii but not custom spacing. If your application needs different spacing,
keep the full token snapshot and use it consistently across components.

### Spatial grammar

Choose a gap based on how the two elements relate:

| Relationship | Typical token | Current scale | Examples |
| --- | --- | --- | --- |
| Optical correction | `xxs` | 2 px | icon baseline, compact separator |
| Parts of one control | `xs` | 4 px | menu icon/label, title/description |
| Closely related controls | `sm` | 8 px | button icon/label, dialog actions |
| One content group | `md` | 12 px | notification columns, compact form rows |
| Separate groups in one section | `lg` | 16 px | panel padding, form groups |
| Separate sections | `xl` | 24 px | major blocks in a page or inspector |
| Major region boundary | `xxl` | 32 px | empty-state breathing room, page bands |

These values describe the current default scale, not literals to repeat. Use
`cx.theme().spacing_tokens()` or the corresponding GPUI scale helpers for the
ecosystem default. A product-owned scale should preserve the ordering and
relationships and must be passed through the application's own design-system
context rather than assumed to persist in the global GPUI Component theme.

Use these rules when resolving horizontal and vertical space:

1. Let the component set its padding and the parent set the gap between
   components.
2. **Vertical rhythm shows grouping.** The gap between a title and its
   description is smaller than the gap from that description to the next
   section. Equal gaps imply equal relationships.
3. **Horizontal space supports scanning.** Repeated rows keep icons, labels,
   values, badges, and trailing actions on stable columns.
4. Think in leading and trailing edges even when the API uses left and right.
   That leaves room for right-to-left layouts.
5. **Do not double padding.** A card placed in an already padded panel should
   not automatically add another full panel inset.
6. **Use optical alignment sparingly.** A one- or two-pixel correction is valid
   for icon or glyph geometry, but document why it differs from the scale.

These examples show how the current components use the scale:

| Component | Spacing |
| --- | --- |
| Buttons | 4 px between contents at small sizes and 8 px at normal sizes |
| Dialog headers and footers | 8 px internal gap |
| Compact list and menu rows | 4 px vertical and 8–12 px horizontal padding |
| Sheet headers | About 16 px leading and 12 px trailing space to allow for the close control |
| Sheet footers | 16 px horizontal and 12 px vertical space |
| Notifications | 16 px horizontal padding and 12 px between the icon, message, and action columns |

Apply the pattern rather than copying the numbers. Keep controls tight inside,
make rows easy to scan, and leave more space at the edges of containers than
between their contents.

### Proportion and layer hierarchy

Start with content requirements, then set proportions. Avoid arbitrary halves
when one pane has a clearly different role.

- A navigation sidebar should be wide enough for stable labels but visibly
  subordinate to the work area. Give it a minimum, preferred, and maximum
  width rather than a percentage alone.
- In master–detail layouts, let the collection remain scannable and give the
  detail pane the surplus. A roughly one-third/two-thirds starting point is
  often useful, but content constraints are authoritative.
- Inspectors and auxiliary sheets should not cover the primary object by
  default. They should be resizable or dismissible when their content grows.
- Use a narrow dialog for a short confirmation and a medium one for a form.
  Give complex tasks a window or page of their own. Don't widen a dialog just
  to add whitespace.
- Reserve the strongest elevation for the topmost decision layer. Within a
  layer, show hierarchy with backgrounds and hairlines instead of larger
  shadows.

For each major region, specify the smallest usable size, a comfortable default,
and how to use extra space. Save split positions that reflect user preferences.
Clamp them to the current window when restoring them.

### Alignment details

Choose shared alignment lines (spines) as you lay out each surface. These can
be leading and trailing edges, text baselines, center lines, or fixed columns.
Keep components at the same level on the same line across the whole surface,
even when they are different types.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/alignment-spines-dark.svg">
  <img src="images/alignment-spines.svg" alt="Alignment spines across a desktop surface">
</picture>

Vertical red lines sit beside shared edges or control centers for content,
status, time, and trailing actions. Horizontal lines sit beneath text baselines
or pass through a row center to show bottom and vertical-center alignment. The
compact comparison shows a one-pixel difference in the rendered result. Fix
it in the layout that controls both positions.

- Give sibling regions a shared content inset. A heading, toolbar, list row,
  empty state, and footer that describe the same level should not each invent a
  slightly different leading edge.
- Repeat column geometry through the whole region. Headers, rows, summaries,
  loading states, and inline editors should reserve the same lanes for identity,
  metadata, status, numbers, and actions.
- Align related controls across rows and sections. Form labels, fields,
  descriptions, and validation messages should reveal a stable vertical grid
  when the page is scanned from top to bottom.
- Keep horizontal bands coherent. Items sharing a toolbar, title bar, status
  bar, or row should use one baseline or center line instead of individually
  tuned offsets.
- Introduce indentation only for real hierarchy, containment, or disclosure.
  Decorative indentation makes siblings look subordinate and breaks the
  surface's reading line.
- When a nested level ends, return exactly to the parent spine. Do not let
  accumulated padding drift across nested containers.
- Reserve space for optional content. Missing icons, badges, descriptions, or
  trailing actions must not move the remaining labels. Use fixed slots or
  columns when people compare rows.
- Align major regions with one another where their hierarchy matches. Sidebar
  headers, content titles, split panes, toolbars, and bottom bars need not share
  every coordinate, but coincident levels should form visible continuous lines.

Start with the shared alignment line. Depart from it only to communicate
meaning or hierarchy, not because components have different padding. For
example, indent a child, put a primary value ahead of its metadata, or
separate a destructive action.

If two edges or gaps should match, even one rendered pixel of difference is a
defect. Measure the resolved bounds at representative window sizes, zoom
levels, and display scale factors. Compare coordinates and distances rather
than relying on a quick look at a screenshot.

The rendered-pixel tolerance is a verification rule, not permission to patch
the code with raw pixel offsets. Equal relationships should resolve from the
same `rem` helper, spacing token, grid definition, or shared component inset.
Fix the common owner when they differ. Account for fractional layout and device
rounding so intended spines land on the same physical pixel instead of drifting
at particular zoom levels.

- Align text by baselines, not by bounding-box centers, when mixed sizes share
  a row.
- Center icons in a fixed slot so labels do not move when icons differ in
  intrinsic width.
- Right-align comparable numbers. Left-align prose and identifiers unless the
  locale requires otherwise.
- Keep trailing row actions and disclosure indicators in fixed-width lanes.
- Align form controls by their interactive frame, not by help text below them.
- Use `justify_between` only for items that belong on opposite edges. Don't
  use it to compensate for missing structure in the middle.
- Draw each hairline once on the component that owns the boundary.
- Place a scrollbar at the trailing edge of the panel, editor, or window that
  scrolls. Content padding can move text and rows inward but must not move the
  scrollbar. Reserve a gutter when content needs clearance.

### Density tiers

Use medium density by default. Set density for a whole area rather than one
control at a time.

| Density | Size | Use |
| --- | --- | --- |
| Comfortable | large | Onboarding, sparse forms, and prominent decisions |
| Standard | medium | Most application chrome and workflows |
| Compact | small | Toolbars, menus, tables, and repeated data in professional tools |
| Extra compact | xsmall | Exceptionally dense utilities, never the default for a whole application |

Button frames are commonly about 20, 24, and 32 px high. Large inputs and data
controls can reach about 44 px. Table rows are about 26, 30, 32, and 40 px.
Use the component's `Size` API to scale typography, icons, padding, and hit
targets together. Changing only the outer height usually misses these details.

### Zoom, base font, and `rem`

At every zoom level, preserve the proportions between title and body, control
and icon, inner and outer spacing, and primary and secondary regions.

GPUI Component uses a relative scale like
[Tailwind CSS](https://tailwindcss.com/docs/theme). `Root` sets the window's
`rem` to the theme's base `font_size`. Helpers such as `text_sm()`, `gap_2()`,
`p_4()`, `h_8()`, and `size_4()` use that value so type, spacing, controls, and
icons scale together.

Keep these proportions as the interface scales:

- Type steps keep the same hierarchy around the base body size.
- Spacing steps keep the same grouping relationships around the type.
- Control frames, icons, and hit targets scale with their labels.
- Pane minima and comfortable widths account for the scaled content.
- Corner radii and focus treatment remain optically consistent with the
  control frame.

Do not implement zoom by changing text size alone. A larger label inside a
fixed-height button, a larger document inside fixed pane minima, or larger rows
inside a stale virtual-list measurement destroys the original rhythm and can
clip content. Scaling every physical pixel, even hairlines, can make the
interface look heavy.

As a rule, application layout should not call `px(...)` directly. Use GPUI's
rem-based scale helpers (`p_2`, `gap_3`, `w_64`, `text_sm`, and related
builders) or semantic component sizes. Reserve fixed pixels for physical or
raster boundaries such as a one-device-pixel hairline, a platform window inset,
a bitmap dimension, a minimum hit-test tolerance, or geometry that must match
an external surface. Audit and document these exceptions. Keep spacing,
typography, icon sizes, and ordinary control geometry on the relative scale.

Test interface zoom at several base-font values, not just the default. Verify
hierarchy, wrapping, truncation, minimum window size, pane resizing, focus-ring
clearance, popup placement, and virtualized row measurement. Dock's panel zoom
is different. It expands one container to fill its area and keeps its chrome.
It doesn't change `rem` or the application scale.

### Surfaces and elevation

Use elevation to show stacking rather than importance. Keep the base window
flat and separate regions with lines and background contrast. Popovers, menus,
dialogs, and notifications can use progressively stronger shadows as they stack
above other content. Don't put a shadow on every card.

All surfaces of the same kind should share one treatment. GPUI Component, for
example, deliberately gives popup families one themed popover surface so
Popover, Select, Combobox, DatePicker, and menus do not drift apart. When an
application invents another anchored surface, reuse that semantic treatment
instead of approximating it with unrelated border and shadow literals.

### Typography and icons

Use the platform UI font for interface text and monospace only for code,
identifiers, shortcuts, and aligned numeric data. Keep body text readable and
avoid excessive uppercase or letter spacing, especially for CJK text.

Use one icon family across the product. Supplement labels with icons, but
don't use an icon alone for an unfamiliar action. Give every icon-only button
an accessible name. Follow the tooltip policy below for visual explanations.
Reserve filled or colored icons for states.

## Layout patterns

### Choose a stable shell

Most desktop applications fit one of these layouts:

| Layout | Structure |
| --- | --- |
| Single workspace | Toolbar or title bar above one primary view |
| Sidebar workspace | Persistent navigation beside a changing detail view |
| Master–detail | Resizable collection and detail panes |
| Document workspace | Tabs or a dock area for multiple long-lived objects |
| Utility window | One focused task with a short, fixed sequence of actions |

Keep global navigation stable while content changes. Give the primary work area
the remaining space with `flex_1()` and `min_w_0()` / `min_h_0()` where
overflowing children must shrink. Use `Scrollable`, `VirtualList`, `Table`, or
`DockArea` for their intended behavior instead of rebuilding scrolling or pane
management from nested `div`s.

Preserve the title bar's drag region. Don't use ordinary title clicks for
infrequent edits. Provide an explicit Rename command for the object and a
keyboard path where appropriate.

### Responsive desktop windows

Plan for narrower windows:

1. Preserve the primary task.
2. Let resizable regions shrink to a documented minimum.
3. Collapse secondary labels or inspectors.
4. Move infrequent actions into a menu.
5. Scroll only the region that overflows.

Do not hide an action without providing another path to it. Avoid making the
entire window scroll when only a list or document body should scroll.

Long content can prevent even a `flex_1()` child from shrinking. Specify which
panes can shrink, truncate, wrap, or scroll, and implement those rules. Clipping
a region also clips outward focus rings. Keep keyboard focus visible when you
handle overflow.

### Forms and settings

Use a visible label for each field and place help or validation next to the
field it describes. Align related fields, but do not force long labels into a
narrow fixed column.

- Use `Checkbox` for independent choices.
- Use `RadioGroup` for a few visible options.
- Use `Select` for a longer list.
- Use `Switch` for a setting that takes effect immediately.

While a submission is in progress, disable resubmission and keep the user's
input. Show the result near the action. Use dialogs for short decisions and a
full page or sheet when people need to explore options or fill in many fields.

Show loading indicators only while people have to wait. If a settings panel's
contents are available, switch to it immediately. Use a skeleton only when the
content is still loading and you know its shape.

## Components and composition

GPUI Component provides consistent defaults. As in Shadcn, combine the parts
to suit the task and let the application determine what the controls mean.

- Choose variants by meaning. Reserve primary for the explicit default action
  that commits a decision, usually the action Enter invokes. Don't use it just
  because an action is frequent, desirable, or the only one available. In a
  management toolbar, `Add` normally takes a default Button. In a form, `Create`
  may be primary. Use `danger` for destructive actions and `ghost` for toolbar
  actions that need less emphasis.
- Prefer explicit compound parts and render callbacks over styling arbitrary
  descendants.
- Keep a repeated pattern consistent across the product. Wrap it in an
  application component when it carries domain language or policy.
- Choose the standard component for the job. Menus, dropdown menus, popovers,
  selects, and command palettes have different rules for selection, focus,
  keyboard handling, dismissal, and layout.
- Preserve the component family's geometry. Menu rows share vertical and
  horizontal padding, height, icon and checkmark slots, separators, radius, and
  state treatment. Do not imitate one menu with a custom popup whose spacing
  only approximates the system.
- Do not wrap a library component merely to rename every method or freeze all
  of its capabilities.
- Put reusable behavior in `gpui-base` without application styling. Keep themed
  presentation in GPUI Component or the application.

## Interaction states

### Make the result understandable before the click

Use familiar desktop controls and positions so people can predict the result.
Name the action and object in the label. Show availability through the control's
state and make feedback match the promised outcome.

Do not label a Button `Save` if it opens a configuration flow, or `Delete` if
it only removes an item from a group. Name the scope when context does not make
it clear. Respond immediately to activation, prevent duplicate submission
during longer work, and show the result near the object that changed. Add a
success message only when the result itself is not visible.

Every interactive control should be designed for:

| State | Design requirement |
| --- | --- |
| Rest | Clear affordance without visual noise |
| Hover | Subtle pointer feedback, never the only cue |
| Pressed | Immediate press feedback |
| Open / pressed | Persistent feedback while an attached popup is open |
| Focus visible | High-contrast keyboard focus ring |
| Selected / checked | Persistent state distinct from hover |
| Disabled | Lower emphasis and no misleading hover/pressed response |
| Loading | Preserve context, prevent duplicate actions, and explain long waits |
| Error | State what happened and how to recover |

Use GPUI's focus system and Actions for commands that should work from the
keyboard. Match familiar desktop shortcuts, expose shortcuts in menus or
tooltips, and keep focus in a logical place after opening or dismissing an
overlay.

Keep the selection visible in tabs, segmented choices, selectable rows,
filters, and navigation. A Button that opens a dropdown must stay visibly
pressed or open until the popup closes. Hover alone can't show which button
owns an open popup.

In a segmented control, the selected fill and unselected surface must share
the container's silhouette. Neither may square off an end corner or make a
boundary appear heavier than its peers.

Show selection on the navigation item, list row, or tab itself. Use a fill,
stronger foreground, or heavier type. Don't add a leading bar or one-sided
border. That web convention breaks the rounded outline and adds an edge that
competes with the text alignment.

For reversible changes, prefer undo or a temporary notification. For a serious,
irreversible action, use an `AlertDialog`. Name the specific object and explain
the consequence in the confirmation.

### Pointer conventions

Use the default arrow cursor for buttons, checkboxes, menu items, tabs, and
other native controls. Use a pointing hand for links and content that behaves
as a link. Use text, resize, grab, and prohibited cursors only when they
describe the current action. The cursor can't replace the control's visible
state or accessible role.

People who use a keyboard or assistive technology may never hover. Keep hover
effects modest and never make hover the only way to find a destructive or
essential action. You may reduce emphasis on contextual row actions at rest
if selection, the keyboard, or a context menu still provides access.

### Prefer desktop command surfaces over hover toolbars

Choose a location based on how often people use the command and what it affects:

- Keep the main action and frequent commands visible as labeled Buttons or
  familiar toolbar controls.
- Use a visible `DropdownMenu` trigger for secondary commands in the current
  region, such as toolbar overflow, document actions, or an account menu.
- Use `ContextMenu` for the selection or object under the pointer. Examples
  include rename, duplicate, reveal, and remove. For essential commands, also
  provide a menu bar, toolbar, keyboard, or detail view alternative.
- When a command has a natural shortcut, expose it through an
  [Action and key binding](../../gpui-kit/references/gpui/action.md).
- Reveal an icon on hover only as a shortcut to a command available elsewhere.

GPUI Component's menus handle arrow keys, confirmation, cancellation, disabled
items, separators, submenus, shortcuts, focus transfer and restoration, and
nested-menu dismissal. A custom strip of hover buttons would have to reproduce
all of this. Keyboard users and many people who use assistive technology
wouldn't see it.

Don't hide commands in a menu just to simplify the appearance. Keep dangerous
actions separate and clearly labeled. Use the same verb, icon, shortcut,
enabled state, and result wherever a menu item appears.

### Buttons for commands and links for external resources

Use a Button to change application state, confirm a decision, open a tool,
submit data, or run a command.

| Button | Use |
| --- | --- |
| Primary | The one emphasized action that commits a decision |
| Default | Ordinary visible actions |
| Outline | A clear boundary with less emphasis |
| Ghost | Familiar toolbar and inline actions that need little emphasis |
| Icon | Well-known symbols only. Supply an accessible name and a tooltip when the meaning or scope is unclear. |

Do not assign primary because a Button is the only action on screen, because it
is placed at the top right, or because the team wants more clicks. Primary
communicates default commitment and keyboard behavior. If activation is merely
an ordinary command such as adding an item, opening a tool, or refreshing a
view, use a default, outline, or ghost Button according to its local hierarchy.

Reserve an underlined Link and the pointing-hand cursor for resources outside
the application, such as a URL, web page, online documentation, or email
address. Underline only what opens in a browser or mail client. Don't style
Delete, Save, Refresh, Add, a menu trigger, or internal navigation as a link
to reduce emphasis. That hides the control's purpose and gives it the wrong
accessibility role.

The verb “View” doesn't make an internal destination a Link. Open a full
report, analysis, details panel, or local record with a Button, row, card,
tab, or disclosure control. Use a short label such as `Full analysis` when the
card already makes the destination clear.

Use the native navigation component or a Button or Action for sidebar rows,
tabs, breadcrumbs, list items, local views, and workspace changes. Adjust
emphasis with a Button variant or the navigation component's selected state.

## Feedback and overlays

Choose the smallest surface that fits the decision:

| Surface | Use |
| --- | --- |
| Tooltip | Short explanation or shortcut |
| Popover | Contextual controls that don't interrupt the task |
| Menu | Compact list of actions |
| Notification | Asynchronous status that doesn't require a decision |
| Dialog | Focused decision or short form |
| Alert dialog | Explicit confirmation of a consequential action |
| Sheet | Supplementary work that needs more persistent space |

Use tooltips to supply missing information rather than restate an obvious action.
Reserve it for an unfamiliar symbol, ambiguous scope, or a useful shortcut
that is otherwise hidden. Repeated, recognizable commands such as Copy and
Download in a message footer need accessible names and keyboard access, but
their hover labels add interruption rather than clarity.

An Alert interrupts the visual hierarchy even when it does not open a modal.
Use it for important, exceptional information that needs attention in the
current task, not as a decorated container for ordinary descriptions, tips, or
empty space. Prefer inline help, muted text, or a normal section when the
content does not require immediate notice or action.

Avoid stacking overlays. Escape should dismiss the topmost dismissible layer,
and focus should return to the trigger or the next logical target.

An overlay action must refer to an object or state the overlay actually shows.
For example, expose `Clear history` only when a distinct recent-history section
is visible and contains entries. Search results, recent items, and favorites
are different collections. Label and separate them. Hide an action that
doesn't apply or disable it and explain why. Avoid an ambiguous trash icon in
a footer.

Use a footer for shortcuts, status, or actions that apply to the whole surface,
not as a place for leftover commands. For every item, make it clear which
object it affects, why it's available now, how far it applies, and what changes
on screen when someone invokes it.

## Motion

Use motion to explain change, not as decoration. Use short transitions for
appearance, dismissal, expansion, and spatial continuity. Avoid animating large
layout changes when opacity or transform communicates the same relationship.
Honor reduced-motion preferences, never require animation to understand state,
and do not add a default animation to every component.

Motion policy belongs to the styled or application layer. Base may own the
lifecycle mechanism or geometry needed for a transition, but it should not
decide that every product fades or slides. Give independently animated values
stable identity, and make interruption reverse smoothly from the currently
sampled value rather than restarting from an old endpoint.

As the pointer or scroll position moves among related targets, keep the preview
visible. Update its content or position in place. Dismiss it only when the
interaction ends. Fading it out and back in on every update causes flicker.

## Designing data-heavy interfaces

In dense tables, trees, command palettes, editors, and docks:

- Keep headers and primary row identity visually stable.
- Align comparable values and use tabular numerals where appropriate.
- Distinguish focus, hover, active row, and multi-selection.
- Keep sorting and filtering visible and reversible.
- Preserve selection by domain identity across filtering and reordering.
- Virtualize large collections without changing keyboard semantics.
- Use progressive disclosure for secondary columns and inspectors.
- Provide a useful empty state that explains the next action.

Choose a table for comparison across consistent fields, a list for scanning
heterogeneous items, a tree for real hierarchy, and a dock only when users need
to arrange long-lived tools or documents. Do not use a complex data component
as a visual style.

## Interface language

Choose consistent names for a feature's destinations, objects, commands,
states, and outcomes rather than translating implementation terms one by one.
Use the shortest wording that stays accurate in context.

### What the layout already says

- Name a sidebar destination after the object or area. Use `Users` instead of
  `User Management` and `Shortcuts` instead of `Shortcut Configuration Management`.
- A column of actions can omit an `Operation` heading.
- A dialog titled `Delete “Roadmap”?` doesn't need to repeat the question in
  its body.

Add text when it changes the decision. Explain the scope, irreversible
consequences, unusual prerequisites, or ways to recover when the layout alone
can't answer those questions.

Use nouns for destinations and objects (`Users`, `Appearance`, `Orders`), verbs
for commands (`Save`, `Duplicate`, `Export`), and adjectives or short phrases
for states (`Offline`, `Up to date`, `Pending review`). Avoid wrappers such as
`Management`, `Module`, `Page`, `Function`, `Operation`, and `System` unless the
word distinguishes a real domain concept.

### Write naturally in each language

Keep the same intent, hierarchy, and terminology across languages. Adapt word
order, length, politeness, and parts of speech to the language of the interface.
For example, English `Users` can convey a Chinese term that translates literally
as “user management.”

Choose a label by its role and neighbors. Under `Settings`, `Account` is often
enough. `Account Settings` repeats the heading, and the singular
`Account Setting` sounds unnatural.

Maintain a small product lexicon for recurring objects, commands, and states.
Use the same term in the toolbar, menu, context menu, dialog, shortcut search,
and documentation unless the context changes its meaning. Review the rendered
interface. Adjacent labels often reveal repetition or inconsistent scope that
you'd miss in a locale file.

In localized technical writing, preserve an established framework term when a
translation would be less precise. Keep API identifiers in their original form
and format them as code. Do not retain ordinary foreign words merely to sound
technical. Explain a retained term on first use when needed, then use the same
form throughout the interface, documentation, and API examples.

### Buttons and confirmation dialogs

Use one or two words for most buttons. Name the result rather than the gesture
or component. Prefer `Save`, `Move`, or `Delete` to
`Click to save`, `Perform move`, or `Confirm deletion`. Use `Cancel` consistently
for the action that leaves without committing. Reserve `OK` for acknowledging
purely informational content.

Use a longer label to explain a consequence or distinguish choices that people
might confuse. Examples include `Delete from this group`, `Delete everywhere`,
and `Restart without saving`. Don't repeat the dialog title or body.

Use the most specific concise result as the confirmation label when possible:

| Context | Weak | Prefer |
| --- | --- | --- |
| Delete dialog | `Yes`, `Sure`, `Confirm deletion` | `Delete` |
| Unsaved changes | `Confirm`, `Yes` | `Discard changes` |
| Pure acknowledgement | `Confirm operation` | `OK` or `Done` |
| Complex consent whose result has no clear verb | `Yes` | `Confirm` |

`Confirm` is a useful fallback when the surrounding dialog fully names a
complex commitment and no shorter result verb is accurate. It should not
replace a clear command. `Sure` is conversational rather than a stable English
command and is too ambiguous for the standard vocabulary.

Keep a confirmation dialog to one decision:

- Name the decision or condition in the title, as in `Delete “Roadmap”?`.
- Add body text only to explain scope, consequences, or recovery.
- Offer `Cancel` and the result, such as `Delete`.
- Style destructive actions accordingly and keep the wording precise.

Avoid generic titles such as `Notice`, `Warning`, `Error`, and `Confirmation`
when the actual condition can be named. Avoid ritual phrases such as “Are you
sure you want to…”, “Would you like to…”, “Please note that…”, and “successfully”
when the structure or state already communicates them. Courtesy should come
from a calm, respectful tone, not repeated `please`.

### Capitalization, punctuation, and symbols

Use sentence case for English UI by default. Write `Reset layout` rather than
`Reset Layout` or `RESET LAYOUT`. Preserve proper nouns and acronyms. Follow a
platform convention such as title case for native menu commands only when the
platform integration benefits from it, and apply that convention consistently
within the component class.

ALL CAPS can provide restrained typographic emphasis for very short section
labels, eyebrows, statuses, established acronyms, and code-like identifiers.
Its compact shape and measured tracking can form a level similar to bold type,
but it does not belong on Buttons, long headings, sentences, or dense lists. Do
not combine uppercase, strong color, and bold weight in the same region.
Avoid automatic case conversion. Preserve the intended casing of product names,
acronyms, and localized text.

Labels, buttons, menu items, tabs, headings, placeholders, and short states do
not take a final period. Complete explanatory, warning, and error sentences do.
Avoid exclamation marks in routine success and failure messages. In Chinese,
use full-width punctuation in sentences and omit terminal punctuation from
short control labels by the same semantic rule.

Use the single ellipsis character (`…`), not three periods. Append it to every
Button or MenuItem that opens a dialog, sheet, or separate window, and to a
command that requires more input or choices before it can complete, such as
`Settings…` or `Export…`. An immediately executed command does not take an
ellipsis. Use an indeterminate progress indicator, not decorative dots, to
communicate ongoing work.

Errors should say what happened and, when useful, the next recovery action.
Success feedback should name the resulting state only when that state is not
already visible. Prefer `Couldn’t save. Check your connection and try again.`
to a technical code or a long apology. Omit a `Saved successfully` toast when
the document visibly becomes saved.

## Internationalization and platform fit

Copy must survive expansion, CJK typography, and different shortcut notation.
Do not size a control from one English label. Keep text out of raster assets,
avoid concatenating translated fragments, and let labels wrap or truncate only
where the product defines a recovery path such as a tooltip.

Respect platform conventions such as Command versus Control, native window
decorations, system appearance, scrollbar behavior, menus, and notification
capabilities. Keep the product's information architecture consistent, but
don't sacrifice familiar behavior to make every pixel match across platforms.

## Guidance for AI-generated interfaces

An AI changing a GPUI interface should first inspect the nearest feature,
theme tokens, and component documentation. It should state the primary task,
state owner, component composition, and keyboard path before generating code.
It must not infer an API from React/Shadcn examples or invent a GPUI method
because the name seems plausible.

The work is incomplete until a person can explain why the hierarchy, density,
components, and any exceptional literal values fit the product. Check keyboard
behavior, focus, dynamic content, themes, resizing, and failure states. A
screenshot alone can't show all of these.

## Accessibility checklist

Check each item before finishing a screen:

- Every action is reachable and operable by keyboard.
- Focus order follows visual and task order.
- Focus remains visible and is restored after overlays.
- Controls have accessible names and icon-only controls have tooltips when
  their meaning, scope, or shortcut needs explanation.
- Text and meaningful boundaries have sufficient contrast.
- Status is not communicated by color alone.
- Disabled and read-only states are distinguishable.
- Labels, errors, and descriptions remain near their controls.
- Content remains usable with longer translations and larger text.
- Pointer targets are comfortably sized even in a dense layout.

## Design review checklist

Review the decisions behind the interface rather than listing components.
Ask these questions in order:

1. **Is the task clear?** Can a new user recognize the purpose, primary action,
   and next step without learning, guessing, or experimenting?
2. **Does every action keep its promise?** Do the label, control, state, scope,
   feedback, and result describe one consistent outcome?
3. **Is hierarchy decisive and restrained?** Does the core feature receive the
   space it deserves while strong color, bold type, badges, alerts, and primary
   Buttons remain scarce?
4. **Could the interface do less, better?** Can an entry point, option, or state
   be removed, combined, or deferred without weakening the complete task?
5. **Is the structure exact?** Do peers share alignment spines, equal gaps stay
   equal to the rendered pixel, and scrollbars sit at the edge of their actual
   scrolling region?
6. **Does it follow the component system?** Do standard controls retain their
   geometry, states, keyboard behavior, and dismissal model, with appearance
   supplied by theme and scale tokens?
7. **Does it remain usable in every state and constraint?** Verify keyboard and
   focus behavior, empty/loading/failure/permission states, longer translations,
   zoom, minimum window size, and reduced motion.
8. **Has it been tested in a real window?** Complete the task with real
   components, copy, and representative content. Don't rely on an ideal
   screenshot.

Continue with [Coding Guides](../../gpui-kit/references/coding-guides.md) to
put these decisions into GPUI code.
