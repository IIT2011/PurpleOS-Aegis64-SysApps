# Release process (single `stable` channel)

There is exactly one release channel: `stable`. Development builds, CI
artifacts, and `ap-pack keygen` dev-signed bundles are **not** releases
and must never be catalogued as `stable`.

## Cutting a stable release (owner-authorized, manual)

1. All required CI green on `main`; affected applications build for
   `x86_64-unknown-none` via their `build.sh`.
2. Security review appropriate to the change (capabilities, signing,
   parser/trust code) — see `SECURITY.md`.
3. Bump each released application's version (`app.toml` + `Cargo.toml`
   independently) and record notes in `CHANGELOG.md`.
4. Sign with the **owner's publisher key** (kept outside this repo and
   outside CI logs) using the canonical packer from a PurpleOS-Aegis_64
   checkout. Add/update the `APTRUST1` policy line and have the Creator
   sign the policy; rebuild/re-sign the OS image. (`ap-pack keygen` keys
   are never release keys.)
5. Validate every bundle: `ap-pack validate --pubkey <publisher-pub>`,
   record `package-sha256` + `key-id` in
   `../applications/catalog.toml` with `status = "stable"`, channel
   `stable`.
6. Only then may a GitHub Release be created (manual dispatch of
   `.github/workflows/release.yml` with the owner signing secret present,
   or an equivalent owner-run local publish). The workflow fails closed
   when no signing secret is configured.
7. Rollback = publish previous signed bundles + previous signed trust
   policy and rebuild the image (today's revocation/rollback mechanics;
   no hardware anti-rollback exists yet). Capability increases between
   versions need the same authorization as a new grant — updates never
   silently widen scope.

Do not tag or announce a release before step 5 verifies. Do not declare
Purple OS or these applications "stable" before the first stable OS
release actually ships.
