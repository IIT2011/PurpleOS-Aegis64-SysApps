# `app.toml` — source-side application manifest schema

`app.toml` lives next to each application's `Cargo.toml`. It is **not**
embedded in the `.apapplication` bundle (the bundle carries the fixed
336-byte APAPP200 header). It feeds packers and catalog generation so
bundle fields are declared once, in source control, instead of being
re-typed per build machine.

| Field | Type | Required | Notes |
|---|---|---|---|
| `id` | string | yes | Canonical app id: lowercase alnum segments, single dots, ≤21 B (PurpleFS path limit). Must equal bundle filename stem. |
| `name` | string | yes | Display name (≤31 B in bundle). |
| `version` | string | yes | Version label (≤15 B in bundle). Independent per app; x.y.z expected for future ZYRIX metadata. |
| `author` | string | yes | Author *display label* (≤31 B). Never identity proof — publisher identity is the signing key + trust policy. |
| `description` | string | no | ≤63 B in bundle. |
| `capabilities` | string `"0x06"` or int | yes | Requested bundle caps. A request, not a grant (kernel policy decides). Bit 0x04 naming: see ADR-0002. |
| `priority` | int 1..=3 | yes | Bundle priority; policy ceiling today ≤2. |
| `width`, `height` | int | GUI apps | Initial client size; both zero without GUI cap. |
| `stack` | int | no | Packer APEXEC stack size (not a bundle-manifest field). |
| `[zyrix]` | table | no | Reserved for the ZYRIX effort (min_abi, min_kernel, caps_above_bundle, license, dependencies). Dormant: no tooling here encodes it yet (ADR-0004). |

Example: `application-format/examples/hello-purple.app.toml` (copy of the
SDK starter's `app.toml`).

Validation: `ap-pack pack --app-toml` parses this schema (serde/toml);
unknown fields are currently ignored for forward compatibility. Secret
material must never be placed in `app.toml`.
