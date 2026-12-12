# Repository manifest

This repository (`IIT2011/Aegis_Purple-Applications`) is the single
applications monorepo for Purple OS. Invariants:

- **Visibility: PRIVATE.** Established private; changed only by explicit
  owner decision, never automatically (including at first stable release).
- **Branch: `main`** is the sole canonical development branch. No
  permanent per-application branches; no `stable`/`beta`/etc. branches.
- **Channel: `stable`** only. See `../release/README.md`.
- Ownership lives in `CODEOWNERS` (currently the authenticated owner;
  refine as maintainers are appointed — never invent users).

Machine-readable repository metadata beyond this file is intentionally
minimal until ZYRIX's repository format is published by its owner effort.
Stable repository snapshots for ZYRIX consumption will be generated from
`../applications/catalog.toml` + signed bundle digests at release time —
not hand-edited here in advance.
