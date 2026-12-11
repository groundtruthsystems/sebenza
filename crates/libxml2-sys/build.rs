//! Builds `vendor/libxml2` from source and links it statically.
//!
//! zlib, iconv, lzma and ICU are off so no compression or charset library is
//! pulled in at runtime; HTTP, catalogs, XInclude and modules are off so the
//! library has no network or dynamic-loading code paths at all. A system
//! libxml2 is never used: there is no fallback to dynamic linking.

use std::path::PathBuf;

const OFF: &[&str] = &[
    "BUILD_SHARED_LIBS",
    "LIBXML2_WITH_ZLIB",
    "LIBXML2_WITH_ICONV",
    "LIBXML2_WITH_ICU",
    "LIBXML2_WITH_HTTP",
    "LIBXML2_WITH_CATALOG",
    "LIBXML2_WITH_XINCLUDE",
    "LIBXML2_WITH_MODULES",
    "LIBXML2_WITH_HTML",
    "LIBXML2_WITH_DEBUG",
    "LIBXML2_WITH_LEGACY",
    "LIBXML2_WITH_PYTHON",
    "LIBXML2_WITH_PROGRAMS",
    "LIBXML2_WITH_TESTS",
    "LIBXML2_WITH_DOCS",
    "LIBXML2_WITH_READLINE",
    "LIBXML2_WITH_HISTORY",
];

const ON: &[&str] = &["LIBXML2_WITH_SCHEMAS", "LIBXML2_WITH_THREADS"];

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let source = manifest.join("../../vendor/libxml2");
    println!("cargo:rerun-if-changed={}", source.display());

    let mut cfg = cmake::Config::new(&source);
    cfg.profile("Release");
    for opt in OFF {
        cfg.define(opt, "OFF");
    }
    for opt in ON {
        cfg.define(opt, "ON");
    }
    let dst = cfg.build();

    println!("cargo:rustc-link-search=native={}/lib", dst.display());
    println!("cargo:rustc-link-search=native={}/lib64", dst.display());
    println!("cargo:rustc-link-lib=static=xml2");
    println!("cargo:include={}/include/libxml2", dst.display());
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        println!("cargo:rustc-link-lib=m");
    }
}
