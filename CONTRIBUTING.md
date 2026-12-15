# Contributing Guide

Open an issue or submit a pull request if you find a bug or have an idea. Keep your code clean, follow the project's style and organization, and make sure all tests pass. Limit each pull request to one change so it's easier to review and merge.

## GPUI and GPUI Kit

GPUI handles rendering, windowing, and platform integration. GPUI Kit builds on GPUI rather than providing its own implementation. It supplies UI components, application frameworks, developer tools, and native integrations.

Changes to GPUI's core APIs or platform behavior belong in [Mesa Hills Research's fork of GPUI](https://github.com/mesa-hills-research/gpui) (published as `mhr-gpui`) or upstream in Zed. If you can implement an extension without changing GPUI, it's welcome in GPUI Kit.

The workspace `Cargo.toml` pins each `mhr-*` crate to an exact version (`=x.y.z`). The published `mhr-gpui-kit` crates keep those requirements on crates.io. CI runs `bun script/check-gpui-pin.ts` to reject any requirement that isn't exact.

GPUI crates are released individually and can have different versions. Each kit release builds against the versions it was tested with. Apps get new GPUI releases when they update to a kit release that changes the pins. The six published `mhr-gpui-kit*` crates share a version and pin each other to that exact version.

To update GPUI, change the `=x.y.z` requirement in the workspace `Cargo.toml` for every `mhr-*` crate that changed in the release. Include `mhr-gpui-screenshot`. Run `cargo update` for those crates and adapt GPUI Kit to any API changes in the same pull request.

## AI-Assisted Contributions

We welcome contributions written with AI, even if AI generated all the code.
Changes should be thoughtful, focused, and well tested regardless of who
wrote the code. You're responsible for the result. Before opening a pull request:

- Check that the problem is real and the change is necessary.
- Follow existing GPUI and GPUI Kit patterns in the API and implementation.
- Follow GPUI Kit's visual and interaction conventions for UI changes.
- Review and test the code yourself. Run the affected stories or examples.
  Screenshots or recordings help with UI changes.
- Keep the diff as small as practical. Ask AI to avoid unrelated refactoring,
  cleanup, or formatting.

### Describe public API changes

Under `## Public API`, list every public item you add, change, or remove.
Include types, functions, builder methods, actions, re-exports, JavaScript
methods, and TypeScript declarations. Group them by crate. Give each signature
as it appears in the docs and explain its purpose in one line. A reviewer
should be able to assess the API without reading the diff.

For changes to existing items, add a `diff` block under `## Breaking Changes`
showing the old and new usage, even if the old form still compiles. List
additions under `## Public API`. They aren't breaking changes.

When practical, include a fix in a pull request. Code can illustrate the
problem better than a long discussion. We review every pull request and may
decline it.

## Code Style

Read the surrounding code before you start. Match its style and organization.

Before changing a component, read the [Coding Guides](skills/gpui-kit/references/coding-guides.md) and the [Design Guides](skills/gpui-kit-design-guides/references/design-guides.md) for the project's code and interface rules. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the crate layers.

- Name functions, properties, and structs after similar items in the project or in the macOS and Windows control APIs.
- Avoid `Kind` as a type-name suffix. Name an enum after what its variants are.
- Use made-up paths and names in tests, fixtures, examples, and docs (`/home/ada/src`, "Acme Studio").

### Commit messages

For a change to one crate, use `<crate>: <behavior sentence>` as the subject. For example, `gpui-base: A row's caret positions next to a token are its edges`. For a repository-wide change, use the sentence alone. Commit messages are public, so describe the change for any user of the kit.

## Development and Testing

### System dependencies

Use the setup scripts in `script` to install system dependencies:

```bash
./script/bootstrap
```

On Windows, run this in PowerShell:

```powershell
.\script\install-window.ps1
```

### Run the tests

CI tests the workspace with the gallery's test support enabled. This also runs the headless UI tests in `crates/kit/tests`:

```bash
cargo test --workspace --features gpui-component-story/test-support
```

CI also tests the published crates together with only their own features enabled. This catches dependencies on features enabled only by the gallery:

```bash
cargo test -p mhr-gpui-kit -p mhr-gpui-kit-component -p mhr-gpui-kit-base -p mhr-gpui-kit-writing -p mhr-gpui-kit-assets -p mhr-gpui-kit-component-macros
```

Test behavior, interaction, data flow, and regressions. Changes to size or appearance alone don't need tests that assert those properties. Use `#[test]` if you don't need a GPUI context. Use `#[gpui::test]` to render, open a window, or send events.

### Accessibility-driven UI testing

For manual checks of focus, keyboard, selection, menus, or input behavior, use
accessibility actions by default. [Accessibility-driven UI testing](docs/ACCESSIBILITY-UI-TESTING.md)
covers the required Story app launch procedure, how to use the accessibility
tree, and the evidence required to complete a manual check.

### Reviewing UI changes

Check that the UI tests cover the behavior described in the pull request,
including relevant states and edge cases. Identify any specific gaps. Request a
manual check only for a scenario that automated UI tests can't exercise. Name
the scenario and the platform or integration to check. Examples include native
input methods, operating-system accessibility actions, system clipboard
integration, and platform-specific rendering.

### Run the Story gallery

Use the UI test cases in `crates/story` to check changes to existing features. To see all the stories in a gallery of GPUI components, run:

```bash
cargo run
```

### Run a single example

Standalone examples live in `examples/`. See [the examples README](examples/README.md) for the available commands or run a package directly:

```bash
cargo run -p example-editor
```

### Run the scripting shell

The scripting shell (`gpui-shell`, `gpui-component-shell`) and the Shell story use a separate workspace in `shell/`. Keep Git dependencies there so builds in the repository root don't fetch QuickJS or LLRT. Use `--manifest-path shell/Cargo.toml` to run commands in that workspace:

```bash
cargo run --manifest-path shell/Cargo.toml -p gpui-shell -- examples/js_todolist
cargo run --manifest-path shell/Cargo.toml -p gpui-shell-story
cargo test --manifest-path shell/Cargo.toml --workspace --exclude gpui-shell
```

## UI Guides

GPUI Component combines macOS and Windows control conventions with shadcn/ui design. Consult these guides when designing or changing components:

- [Apple Human Interface Guidelines](https://developer.apple.com/design/human-interface-guidelines/)
- [Microsoft Fluent Design System](https://learn.microsoft.com/en-us/windows/apps/design/)
- [shadcn/ui](https://ui.shadcn.com/)

### Rules

- Follow desktop conventions. Use the `default` cursor for buttons and reserve `pointer` for link buttons.
- Use `md` as the default size and in most cases.

## Profile rendering performance

After changing rendering code, profile the app to check the frame rate.

On macOS with the Metal backend, set `MTL_HUD_ENABLED=1` to display the frame rate and other metrics in the Metal HUD. The monitor's refresh rate limits the frame rate, usually to 60 or 120 FPS.

```bash
MTL_HUD_ENABLED=1 cargo run
```

### Profile with Samply

For a more detailed profile, start the Rust app with [Samply](https://github.com/mstange/samply):

```bash
samply record cargo run
```

Perform the actions you want to profile. Press Ctrl-C in the terminal to stop recording. Samply opens the profile in your browser.

## Release a new version

### Use the release script (recommended)

```bash
./script/bump-version.sh x.y.z
```

### Update the version manually

1. Set the new version for all crates:

   ```bash
   cargo set-version x.y.z
   ```

   Set the requirements for all six `mhr-gpui-kit*` crates to `=x.y.z` in the workspace `Cargo.toml`.

2. Commit the changes with the message `Bump vx.y.z`.
3. Tag the commit `vx.y.z`. Push `main` and the tag to the remote.

   ```bash
   git tag vx.y.z
   git push origin vx.y.z
   ```

4. Pushing the tag triggers GitHub Actions to publish the crates to crates.io. The workflow doesn't create a GitHub release.
