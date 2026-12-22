# PadLab · rules for agents

These rules apply to every change in this repository, by people or agents.

## Code is English, the interface is translated

- **All code is in English**: identifiers, file and module names, comments and doc comments,
  log and error messages meant for developers, test names, settings file names and JSON keys,
  CLI flags, commit messages. No Spanish (or any other language) in code.
- **Every text a user reads goes through i18n** (`src/i18n.rs`), never as a literal in code:
  - `t!("module.key")` returns `&'static str`; `t!("module.key", name = value)` fills `{name}`;
    `crate::i18n::plural("module.key", n)` picks `key.one` / `key.other`.
  - Texts live in `locales/es/<module>.json` and `locales/en/<module>.json` (flat objects, one
    file per source module, keys in English `snake_case` relative to the module). A new module
    with texts gets both files and a line in `CATALOGS` in `src/i18n.rs`.
  - Every key exists in **both** languages with the same `{placeholders}`; Spanish is the
    default. `cargo test` fails on a missing key, a key used in code that does not exist, or
    mismatched placeholders.
  - Never store a translated text in data that outlives a frame (settings, profiles, cached
    lists): store an English id and translate when drawing, so switching language (footer
    ES · EN, key L) changes everything at once.
  - Button names on the pad (A, B, X, Y, LB, LT…), product names (PadLab, Claude, Orca) and
    units stay as they are in every language.

## Never break the working app

- Before every commit: `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.
- Settings files the app already wrote keep working: renamed files or keys are read from the
  old name as a fallback (see `Config::load` in `src/controller.rs`).
- Install with `./scripts/macos-bundle.sh`. To restart the running app, stop only its pid
  (`pgrep -f "PadLab.app/Contents/MacOS/padlab --background"`), never `pkill -x padlab`: that
  also kills the wake daemon.
- Orca is an optional add-on: every Orca feature degrades silently when Orca is missing.
- Check UI changes on screen (`padlab --picker`, `--picker-open`, `--picker-letters`, `--hud`,
  `--jump`, `--tab=…`) in both languages before calling them done.
