Closes #[issue number]

## Description

Describe the problem and your changes in English. Limit each pull request to one problem. Keep small improvements small so they're easy to review and merge.

## Screenshot

| Before                       | After                       |
| ---------------------------- | --------------------------- |
| [Put Before Screenshot here] | [Put After Screenshot here] |

## Public API

List every public item you add, change, or remove. Include JavaScript methods and TypeScript declarations. Group items by crate and give each signature with one line explaining its purpose. Remove this section if there are no public API changes.

- `gpui_component::input::Example::builder(value: bool) -> Self` — what it does.

## Breaking Changes

Describe any breaking changes or remove this section if there are none.

- Change 1

```diff
- Old code snippet
+ New code snippet
```

## How to Test

List the tests you ran and explain how to repeat them.

## Checklist

- [ ] I read and followed the [contribution guidelines](../CONTRIBUTING.md).
- [ ] I reviewed the changes and checked any AI-generated code for accuracy.
- [ ] I used `cargo run` to check the affected stories and they passed.
- [ ] For platform-specific changes, I tested performance on macOS, Windows, and Linux.
