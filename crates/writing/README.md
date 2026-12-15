# mhr-gpui-kit-writing

This crate adds spell checking and learned word suggestions to GPUI Kit's
`TextareaState`. Most apps enable the `writing` feature on `mhr-gpui-kit` and
import `gpui_kit::writing`.

- `DictionaryChecker` implements `SpellChecker` using a `Dictionary`. The
  dictionary can combine the bundled English list (SCOWL size 70, feature
  `english`, enabled by default), other word lists, and words the user adds.
  The checker skips code, identifiers, paths, and URLs and ranks corrections
  for typing mistakes.
- `WordSuggestions` implements `SuggestionProvider`. It completes the current
  word and predicts the next using a vocabulary learned locally as the user
  types. `SuggestionMode` controls the pace (Off, Quiet, Eager).
- `Writing` stores state shared by the app's textareas. `WritingOptions` sets
  the file locations.

The bundled word list comes from SCOWL by Kevin Atkinson. See [NOTICE](NOTICE)
for its permissive license.
