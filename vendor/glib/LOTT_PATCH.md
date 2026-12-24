# LoTT glib backport

This is the crates.io `glib` 0.18.5 source (crate SHA-256
`233daaf6e83ae6a12a52055f568f9d7cf4671dabb78ff9560ab6da230ce00ee5`),
with the two-line upstream fix from gtk-rs/gtk-rs-core commit
`b5a4071`, [PR #1343](https://github.com/gtk-rs/gtk-rs-core/pull/1343),
applied to `src/variant_iter.rs`. It fixes the out-pointer mutability issue in
`VariantStrIter` described by [RUSTSEC-2024-0429](https://rustsec.org/advisories/RUSTSEC-2024-0429.html).

GTK3 / WebKitGTK depend on the 0.18 binding family; upgrading glib alone to
0.20 is incompatible. The package version remains 0.18.5, so version-based
advisory scanners may continue to report it: do not dismiss the alert on the
assumption that the version is unaffected. Remove this backport and restore
the registry crate when the supported Tauri / GTK binding stack provides a
compatible upstream release containing the fix. Reassess on dependency updates.
The original MIT license and copyright notices are retained.
