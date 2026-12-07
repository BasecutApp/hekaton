//! Embeds the driving sign's art (0.5.1) from `assets/sign/` (spec in its README): `sign.json`,
//! the mark (`mark/mark_NNN.png`), the click ripple (`ripple/ripple_NNN.png`), the pointer
//! (`pointer/pointer_NN.png`), the tag's optional border and key strip images (`tag/border.png`,
//! `tag/strip.png`) and the tag's
//! fonts (`fonts/*.ttf`, `fonts/*.otf`), each set in name order. Adding or replacing a file and
//! rebuilding is all it takes; no code changes. Anything missing falls back to drawing code.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Files in `dir` whose lowercased name starts with `prefix` and ends with one of `exts`, sorted.
fn files(dir: &Path, prefix: &str, exts: &[&str]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                        let n = n.to_ascii_lowercase();
                        n.starts_with(prefix) && exts.iter().any(|e| n.ends_with(e))
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let sign = root.join("assets").join("sign");
    for sub in ["", "mark", "ripple", "pointer", "tag", "fonts"] {
        println!("cargo:rerun-if-changed={}", sign.join(sub).display());
    }
    let mut code = String::new();
    let sets: [(&str, &str, &str, &[&str]); 6] = [
        ("MARK", "mark", "mark_", &[".png"]),
        ("RIPPLE", "ripple", "ripple_", &[".png"]),
        ("POINTER", "pointer", "pointer_", &[".png"]),
        ("BORDER", "tag", "border", &[".png"]),
        ("STRIP", "tag", "strip", &[".png"]),
        ("FONTS", "fonts", "", &[".ttf", ".otf"]),
    ];
    for (name, sub, prefix, exts) in sets {
        let _ = writeln!(code, "pub(crate) static {name}: &[&[u8]] = &[");
        for f in files(&sign.join(sub), prefix, exts) {
            println!("cargo:rerun-if-changed={}", f.display());
            let _ = writeln!(code, "    include_bytes!(r\"{}\"),", f.display());
        }
        let _ = writeln!(code, "];");
    }
    let _ = writeln!(
        code,
        "pub(crate) static SETTINGS: &str = include_str!(r\"{}\");",
        sign.join("sign.json").display()
    );
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("out dir")).join("sign_assets.rs");
    std::fs::write(out, code).expect("write sign_assets.rs");
}
