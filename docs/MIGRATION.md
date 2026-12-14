# Migration record — PurpleOS-Aegis64-Utilities

- Date: 2026-12-14
- Source: IIT2011/Aegis_Purple-Applications at fd4a4d4e189df6ccc3da22dda1e564dfd36ea3a4
- Method: fresh local clone, git filter-repo path split (applications/purple-files applications/purple-terminal applications/purple-settings applications/purple-monitor libraries SDK application-format manifests),
  push to destination. Source repository not modified.
- Integrity: filtered tree SHA-256 (git ls-tree -r over migrated paths)
  2f190380430219618c8a3b59979c794953ff2dc3d91008d2635e24af51b9c316 — identical before and after filtering.
- Backup: verified bundle Aegis_Purple-Applications-2026-12-14.bundle
  (sha256 fc37adb1a80a33f923eb2bed9968c389dc2ff6bc16cb743077180555eff72e40)
  taken before migration; source repo remains the recovery archive.
