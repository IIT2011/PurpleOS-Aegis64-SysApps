# Purple OS application SDK (monorepo subset)

What exists upstream is preserved, not reinvented:

- **ABI contract:** `PURPLE_GUI_ABI.md` + `AEGIS64_USERSPACE_ABI.md` in
  PurpleOS-Aegis_64; C header `sdk/gui/purple_gui.h` (vendored copy at
  `examples/purple_gui.h` here for reference).
- **Typed Rust bindings:** `libraries/purple-application-api` (syscall
  numbers, startup/event records, window/present/poll wrappers,
  framebuffer helpers). On host targets wrappers return
  `UnsupportedHost` — no fake desktop.
- **Linking:** `build/common/purple_gui.ld` (vendored; kernel copy
  canonical), entry `_start`, static `x86_64-unknown-none`.
- **Packaging:** canonical ELF→APEXEC→signed-bundle flow is the kernel
  tree's `scripts/package_gui_app.py`; `build/packaging/ap-pack`
  packs/signs from APEXEC and validates/inspects/catalogues bundles.
- **Starter:** `examples/hello-purple` — minimal GUI client (startup
  record → window → one present → event loop), `app.toml` included.

## Build the starter

```sh
bash SDK/examples/hello-purple/build.sh
# ELF: SDK/examples/hello-purple/out/hello-purple.elf
```

From there, packaging needs a publisher key (dev: `ap-pack keygen`,
clearly not for release). A bundle only launches on Purple OS once its
publisher is in the Creator-signed trust policy and the image is rebuilt
— see `application-format/specification/README.md`.

Not in this subset (upstream, do not duplicate): `sdk/purple_crt`
(musl-class libc for Linux-ABI guests). The Gecko port tree
(`sdk/gecko*` upstream) now lives with the application at
`applications/firefox/sdk/` — an in-progress, frozen port, not part
of this SDK subset.
Shared Rust UI/theme/storage/IPC crates beyond `purple-application-api`
do not exist yet; upstream apps still carry per-app `font/gfx/ui`
modules. Extracting shared crates is future work gated on per-app builds.
