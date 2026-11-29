# Localization registry

`LOCALES` in `src/lib.rs` is the shared registry for desktop, both overlays,
report viewing, saved settings and AI reply languages. Each entry owns one
catalog of immutable strings. The desktop stores a reference to the selected
entry; changing language does not reload files, rebuild fonts or restart workers.

To add a language:

1. Add `assets/<code>.tsv` with the same keys as `en.tsv`.
2. Add its code, native display name, AI language name and catalog to `LOCALES`.
3. Run `cargo test -p dk2b-locales` and `node scripts/check-localization.mjs`.

The dropdowns and requested AI localizations are generated from the registry.
No enum case, UI branch or language-specific AI schema is needed for new entries.
The named `Language` constants exist only for old settings and test compatibility.

Use `tr(ui, key)`, `language.text(key)` or `language.format(key, args)`.
Parameterized strings use numbered placeholders (`{0}`, `{1}`); translations can
reorder them. Parameters are inserted verbatim, never parsed as templates.
Tests reject missing/extra keys, duplicates, empty values and altered parameters.
The source audit checks registered lookups and direct text in UI controls.

Provider-authored answers, user names/comments, identifiers, shortcuts and canonical
Dota entity names are data, not catalog strings. Saved AI answers are not rewritten
when the UI language changes. New purchase explanations use a locale-code-to-text
map; legacy English/Russian recordings fall back to their original explanation.

`stat.*` labels come from the installed Valve Dota 2 client (English, Russian,
Japanese). The Japanese labels were extracted from the same English keys as the
existing 3375-label reference. `scripts/extract_stat_labels.py` refreshes them
directly into these catalogs and preserves application strings. `term.*` covers
generic tooltip mechanics. Unknown patch-specific labels retain the source value.

Noto Sans JP is bundled as an offline fallback; its license and pinned source are
in `rust/app/assets/noto-sans-jp`.
