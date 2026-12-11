# Vendored libxml2

- Upstream: https://gitlab.gnome.org/GNOME/libxml2
- Version: 2.15.4 (tag `v2.15.4`, commit `96498992efa48d52b0e8b83058bd88dbdaf153c1`)
- Licence: MIT (see `Copyright`)
- Built by: `crates/libxml2-sys/build.rs`, statically, with zlib, iconv, lzma,
  ICU, HTTP, catalogs, XInclude, HTML and modules off.

## What was kept

Only what the library build needs: `CMakeLists.txt`, the `*.in` templates,
the library's `*.c` and `*.h` files, `include/`, `codegen/*.inc`, `VERSION`,
`Copyright` and `README.md`. Left out: tests (`test/`, `result/`, `test*.c`,
`run*.c`), programs (`xmllint.c`, `xmlcatalog.c`, `shell.c`, `lintmain.c`),
`doc/`, `example/`, `fuzz/`, `python/`, `xstc/`, `win32/`, the autotools and
meson files, `NEWS`, and the `codegen/` generator scripts.

## Updating

1. Clone the new tag and copy the same set of files over this directory.
2. Update the version and commit above and `VENDORED_VERSION` in
   `crates/libxml2-sys/src/lib.rs`.
3. Run `cargo test -p libxml2-sys`; CI's `libxml2-link` job re-checks the
   static link on every release target.

Do not modify the vendored files. Do not turn on network, DTD loading or
any library option above without a design change.
