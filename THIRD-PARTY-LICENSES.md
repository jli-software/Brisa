# Third-party licenses

Brisa itself is MIT-licensed (see `LICENSE`). It ships with or is built from
the following third-party work.

## Embedded in the program

| Component | License | Where |
|---|---|---|
| [Inter](https://github.com/rsms/inter) (Inter Variable) | SIL Open Font License 1.1 | `app/assets/fonts/InterVariable.ttf`, license text in `app/assets/fonts/Inter-LICENSE.txt` |
| [Noto Sans](https://github.com/notofonts/latin-greek-cyrillic) | SIL Open Font License 1.1 | `app/assets/fonts/NotoSans-Regular.ttf`, license text in `app/assets/fonts/NotoSans-LICENSE.txt` |
| [Phosphor](https://phosphoricons.com) icons 2.1 (Regular, a few Fill) | MIT | `app/assets/icons/ph/`, license text in `app/assets/icons/ph/LICENSE`, compiled in |
| [Lucide](https://lucide.dev) icons (via gpui-kit-assets; Brisa shows Phosphor in their place, one corner symbol stays) | ISC | compiled in |

## Libraries

| Component | License |
|---|---|
| [GPUI](https://github.com/zed-industries/zed) (as `gpui-fast` / `gpui-pre`) | Apache-2.0 |
| [gpui-kit](https://crates.io/crates/gpui-kit), gpui-component, gpui-base | Apache-2.0 |
| [SQLite](https://sqlite.org) (bundled via rusqlite) | Public domain |
| [minisign-verify](https://github.com/jedisct1/rust-minisign-verify) | MIT |
| [UniFFI](https://github.com/mozilla/uniffi-rs) (Android only) | MPL-2.0 |
| [JNA](https://github.com/java-native-access/jna) (Android only) | Apache-2.0 or LGPL-2.1 |
| [Jetpack Compose](https://developer.android.com/compose), AndroidX, Kotlin (Android only) | Apache-2.0 |
| all other Rust crates in `Cargo.lock` | MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0, MPL-2.0, BSL-1.0, CC0 or Unlicense (each crate's own license applies) |

The full list with versions comes from `cargo metadata` or
[`cargo about`](https://github.com/EmbarkStudios/cargo-about) on `Cargo.lock`.
Crates under MPL-2.0 (`option-ext`, `dwrote`, build-time `cbindgen`, on
Android `uniffi`) are
used unmodified; their source is on crates.io.

## Icon

Brisa's own icon (`packaging/icons/`) is part of Brisa (MIT).
