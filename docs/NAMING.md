# Naming refactor (December 2026)

Finished on 23 December 2026. The renames are on `main` in every GitHub repository.

## Rule

A name states the mathematical notation or domain concept, never the implementation. Aim for 12 characters,
14 at most, and two words at most. A test name identifies its subject among its siblings; its claim goes in a
one-line comment above it. Agent-kit's `math-style` skill carries the rule; `develop/scripts/names.py` reports
long names.

## Closing pass on the home machine

- The pushed renames compile. They had broken two checks: the hash pinned for the shared `publication.rs`
  (Panels and Supply), and the Panels site's source stamp. Both are updated; the site's content is unchanged.
- The 20 Portfolio, finance and lp files held back earlier are applied.
- 15 factory test names and 5 in Canada-Data-Factory that the first pass missed are shortened.
- The 51 Portfolio certificates are rerun. Objectives and solutions equal the previous set.

[naming/renames.csv](naming/renames.csv) lists the renames (original, final, reason). Line numbers of the first
757 refer to the tree before the rebase onto `bde4327`.

## Left as they are

`names.py` still reports declarations over 14 characters or two words, mostly two- and three-word names, Lean
theorem names and the vendored HiGHS bindings. The report is advisory.
