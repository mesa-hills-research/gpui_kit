---
name: sitka-gpui-design-guides
description: Design rules for Sitka (sitka-gpui / gpui-component) desktop applications. Read the full guide before designing or changing a screen, layout, spacing, visual hierarchy, color, density, component choice, interaction state, overlay, motion, data-heavy view, or interface copy. Also read it before reviewing a UI for design quality, explaining the rules, or judging whether a decision follows them.
---

# Sitka Design Guides

Follow the [Design Guides](references/design-guides.md) for all UI work. Read
the guide itself before you start. Don't rely on this summary, an existing
screen, or training data.

If the file is missing, read
[the guide in the repository](https://github.com/mesa-hills-research/gpui_kit/blob/main/skills/sitka-gpui-design-guides/references/design-guides.md).
Its links to the Coding Guides and to GPUI concepts go to the `sitka-gpui`
skill.

## How to read it

For a new screen or a redesign, read the whole guide. For a narrow change,
start with “Design thesis” and “Start from the task,” then read the relevant
section. To find the sections in order, run
`grep -n '^## ' references/design-guides.md`.

| Section                              | Read when                                                              |
| ------------------------------------ | ---------------------------------------------------------------------- |
| Design thesis                        | Always                                                                 |
| Learning from Shadcn                 | Choosing what to borrow from web component libraries                   |
| Start from the task                  | Always. Identify priorities, what each action does, and what to omit. |
| Visual language                      | Color, typography, spacing, radius, borders, elevation, density, icons |
| Layout patterns                      | Window structure, sidebars, toolbars, panels, forms, resizable regions |
| Components and composition           | Picking a component, composing parts, when to build a new one          |
| Interaction states                   | Hover, focus, pressed, selected, disabled, loading, validation, danger |
| Feedback and overlays                | Dialog, sheet, popover, menu, notification, tooltip, dismissal, focus  |
| Motion                               | Any animation or transition                                            |
| Designing data-heavy interfaces      | Tables, lists, trees, dashboards, dense inspectors                     |
| Interface language                   | Labels, buttons, titles, errors, empty states, and other UI text      |
| Internationalization and platform fit | Multi-locale copy, Chinese terminology, macOS/Windows conventions     |
| Guidance for AI-generated interfaces | Always when an agent produces UI                                       |
| Accessibility checklist              | Before finishing                                                       |
| Design review checklist              | Before finishing. Check every item.                                   |

## Required practices

These rules supplement the full guide:

- Follow desktop conventions for keyboard access, window chrome, menus, dense
  data views, resizable regions, and persistent navigation.
- Use `Button` for every in-app command. Choose `ghost` or `outline` for less
  emphasis. Reserve `Link` for external URLs and email addresses.
- Use semantic tokens from `cx.theme()` and rem-based helpers instead of raw hex
  or `rgb(...)`. The spacing numbers in the guide describe the default scale.
  Don't copy them into code.
- Make hover, focus, selection, disabled, loading, validation, and destructive
  states visible. Give each a distinct, consistent appearance.
- Escape dismisses the topmost overlay and returns focus to its trigger.
- Name the object and action. Use `Delete "Roadmap"?` with a `Delete` button
  rather than `Are you sure?` with `OK`.

Finish by checking your work against every item in the Design review checklist.
