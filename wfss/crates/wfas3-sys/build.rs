// Build script of wfas3-sys: checks that the vendored WFAS v3 draft 8 is
// byte for byte the one recorded in WFAS_V3_DRAFT8.sha256, then compiles it
// with the options of its own Makefile, unmodified, into a static library.
// No dependency: the compiler and the archiver are run directly.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Build script of wfas3-sys.

#![allow(clippy::indexing_slicing)]
#![allow(clippy::panic)]
#![allow(clippy::many_single_char_names)]

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

// Options of the WFAS v3 Makefile (draft 8). HARDEN uses -fPIC instead of
// -fPIE, because the library may also be linked into a shared object (the
// Android build); every other option is the Makefile's.
const HARDEN: &[&str] = &["-fstack-protector-strong", "-D_FORTIFY_SOURCE=2", "-fPIC"];
const TP_FLAGS: &[&str] = &["-std=gnu11", "-O2", "-D_DEFAULT_SOURCE", "-w"];
const GLUE_FLAGS: &[&str] = &[
    "-std=gnu11",
    "-O2",
    "-Wall",
    "-Wextra",
    "-Werror",
    "-Wno-unused-function",
    "-Wno-unused-parameter",
];
const CORE_FLAGS: &[&str] = &[
    "-std=c99",
    "-pedantic-errors",
    "-Werror",
    "-Wall",
    "-Wextra",
    "-Wconversion",
    "-Wsign-conversion",
    "-Wshadow",
    "-Wcast-qual",
    "-Wcast-align",
    "-Wstrict-prototypes",
    "-Wmissing-prototypes",
    "-Wvla",
    "-Wundef",
    "-Wswitch-enum",
    "-Wswitch-default",
    "-Wimplicit-fallthrough",
    "-Wnull-dereference",
    "-ftrivial-auto-var-init=zero",
    "-O2",
];
// The layout file of this crate (csrc/): C11 for _Static_assert and
// _Alignof, with the warnings of the core.
const LAYOUT_FLAGS: &[&str] = &[
    "-std=c11",
    "-pedantic-errors",
    "-Werror",
    "-Wall",
    "-Wextra",
    "-Wconversion",
    "-Wsign-conversion",
    "-Wshadow",
    "-Wcast-qual",
    "-Wstrict-prototypes",
    "-Wmissing-prototypes",
    "-Wvla",
    "-Wundef",
    "-O2",
];

fn main() {
    let manifest_dir = PathBuf::from(
        env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| fail("no CARGO_MANIFEST_DIR")),
    );
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap_or_else(|_| fail("no OUT_DIR")));
    let vendor = manifest_dir.join("wfas-v3");

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=WFAS_V3_DRAFT8.sha256");
    println!("cargo:rerun-if-changed=csrc");
    println!("cargo:rerun-if-changed=wfas-v3");
    println!("cargo:rerun-if-env-changed=CC");
    println!("cargo:rerun-if-env-changed=AR");
    println!("cargo:rerun-if-env-changed=TARGET_CC");
    println!("cargo:rerun-if-env-changed=TARGET_AR");

    sha256_selftest();
    check_vendor(&manifest_dir.join("WFAS_V3_DRAFT8.sha256"), &vendor);

    let cc = tool("CC", "cc");
    let ar = tool("AR", "ar");
    let obj = out_dir.join("obj");
    fs::create_dir_all(&obj).unwrap_or_else(|e| fail(&format!("mkdir {}: {e}", obj.display())));

    let hacl = vendor.join("third_party/hacl");
    let tp_inc = [
        inc(&hacl.join("include")),
        inc(&hacl.join("karamel/include")),
        inc(&hacl.join("karamel/krmllib/dist/minimal")),
    ];
    let mut objects = Vec::new();

    let mut hacl_src: Vec<PathBuf> = fs::read_dir(hacl.join("src"))
        .unwrap_or_else(|e| fail(&format!("read hacl/src: {e}")))
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "c"))
        .collect();
    hacl_src.sort();
    for src in &hacl_src {
        let mut args: Vec<String> = strs(TP_FLAGS);
        args.extend(strs(HARDEN));
        args.extend(tp_inc.iter().cloned());
        objects.push(compile(&cc, &args, src, &obj));
    }

    let mut glue: Vec<String> = strs(GLUE_FLAGS);
    glue.extend(strs(HARDEN));
    let mut a = glue.clone();
    a.extend(tp_inc.iter().cloned());
    a.push(inc(&vendor.join("third_party/fiat")));
    objects.push(compile(&cc, &a, &vendor.join("wfas_tp.c"), &obj));
    let mut a = glue.clone();
    a.push(inc(&vendor.join("third_party/libcrux")));
    objects.push(compile(&cc, &a, &vendor.join("wfas_tp_mlkem.c"), &obj));

    let mut core: Vec<String> = strs(CORE_FLAGS);
    core.extend(strs(HARDEN));
    objects.push(compile(&cc, &core, &vendor.join("wfas.c"), &obj));

    let mut lay: Vec<String> = strs(LAYOUT_FLAGS);
    lay.extend(strs(HARDEN));
    lay.push(inc(&vendor));
    objects.push(compile(
        &cc,
        &lay,
        &manifest_dir.join("csrc/wfss_sys_layout.c"),
        &obj,
    ));

    let lib = out_dir.join("libwfas3.a");
    let _ = fs::remove_file(&lib);
    let mut cmd = Command::new(&ar);
    cmd.arg("crs").arg(&lib);
    for o in &objects {
        cmd.arg(o);
    }
    run(&mut cmd, "ar");

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=wfas3");
}

fn fail(msg: &str) -> ! {
    panic!("wfas3-sys build: {msg}");
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_string()).collect()
}

fn inc(p: &Path) -> String {
    format!("-I{}", p.display())
}

fn tool(var: &str, default: &str) -> String {
    env::var(format!("TARGET_{var}"))
        .or_else(|_| env::var(var))
        .unwrap_or_else(|_| default.to_string())
}

fn compile(cc: &str, args: &[String], src: &Path, obj: &Path) -> PathBuf {
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_else(|| fail("bad source name"));
    let out = obj.join(format!("{stem}.o"));
    let mut cmd = Command::new(cc);
    cmd.args(args).arg("-c").arg(src).arg("-o").arg(&out);
    run(&mut cmd, &format!("cc {}", src.display()));
    out
}

fn run(cmd: &mut Command, what: &str) {
    let st = cmd
        .status()
        .unwrap_or_else(|e| fail(&format!("{what}: {e}")));
    if !st.success() {
        fail(&format!("{what}: {st}"));
    }
}

// The manifest lists every file of wfas-v3/ with its SHA-256. A file that
// differs, a missing file or a file not listed stops the build.
fn check_vendor(manifest: &Path, vendor: &Path) {
    let text = fs::read_to_string(manifest).unwrap_or_else(|e| fail(&format!("manifest: {e}")));
    let mut want = BTreeMap::new();
    for line in text.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let (hash, name) = line
            .split_once("  ")
            .unwrap_or_else(|| fail(&format!("manifest line: {line}")));
        if hash.len() != 64 || name.contains("..") || name.starts_with('/') {
            fail(&format!("manifest line: {line}"));
        }
        if want.insert(name.to_string(), hash.to_string()).is_some() {
            fail(&format!("manifest: {name} twice"));
        }
    }
    let mut seen = Vec::new();
    walk(vendor, vendor, &mut seen);
    seen.sort();
    let listed: Vec<String> = want.keys().cloned().collect();
    if seen != listed {
        fail("wfas-v3/: the files differ from the manifest (missing or extra files)");
    }
    for (name, hash) in &want {
        let data = fs::read(vendor.join(name)).unwrap_or_else(|e| fail(&format!("{name}: {e}")));
        if hex(&sha256(&data)) != *hash {
            fail(&format!(
                "wfas-v3/{name}: SHA-256 differs from the manifest"
            ));
        }
    }
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let rd = fs::read_dir(dir).unwrap_or_else(|e| fail(&format!("read {}: {e}", dir.display())));
    for e in rd {
        let e = e.unwrap_or_else(|e| fail(&format!("dir entry: {e}")));
        let ft = e
            .file_type()
            .unwrap_or_else(|e| fail(&format!("file type: {e}")));
        let p = e.path();
        if ft.is_symlink() {
            fail(&format!("symbolic link in wfas-v3/: {}", p.display()));
        } else if ft.is_dir() {
            walk(root, &p, out);
        } else if ft.is_file() {
            let rel = p
                .strip_prefix(root)
                .unwrap_or_else(|_| fail("path outside wfas-v3"))
                .to_str()
                .unwrap_or_else(|| fail("non UTF-8 path"))
                .to_string();
            // The manifest writes paths with '/': on Windows the parts are
            // joined with '\', which would never match.
            #[cfg(windows)]
            let rel = rel.replace('\\', "/");
            out.push(rel);
        } else {
            fail(&format!("special file in wfas-v3/: {}", p.display()));
        }
    }
}

fn hex(b: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        let _ = write!(s, "{x:02x}");
    }
    s
}

// SHA-256 (FIPS 180-4), only to check the vendored files.
const K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let bits = u64::try_from(data.len())
        .ok()
        .and_then(|n| n.checked_mul(8))
        .unwrap_or_else(|| fail("file too large"));
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, c) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 32];
    for (o, x) in out.chunks_exact_mut(4).zip(h) {
        o.copy_from_slice(&x.to_be_bytes());
    }
    out
}

fn sha256_selftest() {
    // FIPS 180-4 examples: "abc" and the 448-bit message.
    let ok = hex(&sha256(b"abc"))
        == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        && hex(&sha256(
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
        )) == "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        && hex(&sha256(b"")) == "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    if !ok {
        fail("SHA-256 of the build script gives a wrong answer");
    }
}
