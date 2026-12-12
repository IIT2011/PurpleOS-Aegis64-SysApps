# `.apapplication` format — summary (canonical spec lives in the kernel repo)

The authoritative specification is `docs/APAPPLICATION_SPECIFICATION.md`
in PurpleOS-Aegis_64. This page summarizes it for monorepo users; if the
two ever disagree, the kernel document + parser win (see ADR-0001). No
change to the format is made from this repository alone.

## Bundle layout (APAPP200 v2)

```
offset 0x000  magic "APAPP200" (8 B)
       0x008  format version u32 = 2
       0x00C  manifest size u32 = 336
       0x010  app id (32 B, NUL-padded UTF-8, lowercase dotted segments)
       0x030  display name (32 B)
       0x050  version label (16 B)
       0x060  author label (32 B)          — display text, NOT identity
       0x080  description (64 B)
       0x0C0  capabilities u32 (parse mask 0x1F)
       0x0C4  priority u32 (1..=3)
       0x0C8  initial width u32 / height u32 (GUI: nonzero; else zero)
       0x0D0  executable offset/size (u32 pair) — mandatory, from 336
       0x0D8  resources offset/size  — optional, contiguous or absent
       0x0E0  reserved u32 pair      — both zero in v2
       0x0E8  metadata offset/size   — optional, contiguous or absent
       0x0F0  signer key id (32 B) = SHA-256(Ed25519 pubkey)
       0x110  Ed25519 signature (64 B)
       336    executable (APEXEC) || resources? || metadata?
```

Rules enforced by the kernel parser and mirrored in
`libraries/apapplication`: text fields NUL-terminated with zero padding
and no control characters; id/name/version-label nonempty; sections
contiguous in table order with no gaps, overlaps, mixed zero pairs,
trailing bytes, or arithmetic overflow; overall size ≤ caller limit
(128 MiB PurpleFS ceiling). Filename must be `<app-id>.apapplication`
(packer-enforced; ids additionally ≤21 B to fit PurpleFS paths).

## Signing

Pure Ed25519 (RFC 8032). Signed message:

```text
"PurpleOS/APAPPLICATION/v2\0" || bundle[0..272] || 64 zero bytes || bundle[336..]
```

Every manifest field and payload byte is authenticated. Verification
resolves the key id through the Creator-signed `APTRUST1` trust policy
and enforces per-app capability (hex) and priority ceilings; launch fails
closed on unknown/revoked keys, ceiling violations, or malformed input.
A valid signature alone makes nothing "safe" and grants nothing by
itself — capabilities are bound to the task by the kernel per operation.

## Capabilities

| Bit | Value | Meaning |
|---|---|---|
| CONSOLE | 0x01 | console I/O |
| GUI | 0x02 | owned windows/input |
| SHELL / STORAGE | 0x04 | same bit, two upstream names (ADR-0002) |
| NETWORK | 0x08 | defined; outside today's grantable envelope |
| SYSADMIN | 0x10 | defined; system-signer + system-scope only |

Today's effective envelope (policy-enforced): requested ⊆ 0x07 and
priority ≤ 2. Metadata/resources confer no capabilities and are mapped
read-only to the owning task.

## Entrypoint / ABI

Executable section is an APEXEC image converted from a static x86-64 ELF
(`_start`, `purple_gui.ld`, ABI v1; ABI v2 Linux-stack guests exist for
musl-class payloads). Runtime contract: `docs/PURPLE_GUI_ABI.md` +
`docs/AEGIS64_USERSPACE_ABI.md` upstream; typed mirror in
`libraries/purple-application-api`. Lifecycle (create → sign → verify →
install → activate → launch → update/remove) is kernel/ZYRIX-owned; this
repo produces and validates bundles, it does not install them.

## Tooling here

- `cargo run -p ap-pack -- validate <bundle> [--pubkey <file|hex>]`
- `cargo run -p ap-pack -- inspect <bundle>`
- `cargo run -p ap-pack -- pack --app-toml <app.toml> --apexec <APEXEC> --out <id>.apapplication --key <seed32>`
  (ELF→APEXEC: kernel `scripts/package_gui_app.py`, canonical)
