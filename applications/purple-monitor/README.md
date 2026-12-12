# Purple Monitor (`purple.monitor`)

Native system monitor and task manager for Purple OS (source integrated
from PurpleOS-Aegis_64 `Apps Sources/purple-monitor/`).

- Bundle caps `0x02` (GUI only), priority 2, initial size 880×560.
- Privileged operations use monitor-only syscalls `0x1119` (telemetry
  snapshot) and `0x111a` (kill/pause/resume/sched policy), gated
  in-kernel on app id `purple.monitor` — not on a capability bit.
  See `docs/PURPLE_GUI_ABI.md` in the kernel tree.
- Build: `./build.sh` (freestanding ELF; signed packaging needs
  `PURPLE_OS_ROOT` + publisher key). Manifest: `app.toml`.
