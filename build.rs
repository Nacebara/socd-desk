use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-env-changed=SOCD_BUILD_SHA");
    let revision = env::var("SOCD_BUILD_SHA")
        .ok()
        .or_else(|| {
            Command::new("git")
                .args(["rev-parse", "--short=12", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        })
        .unwrap_or_else(|| "local".into());
    println!(
        "cargo:rustc-env=SOCD_BUILD={}",
        revision.chars().take(12).collect::<String>()
    );
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-env-changed=SOCD_RC");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    assert_eq!(env::var("TARGET").as_deref(), Ok("x86_64-pc-windows-msvc"));
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app.res");
    let rc = env::var_os("SOCD_RC").unwrap_or_else(|| "rc.exe".into());
    let status = Command::new(rc)
        .args(["/nologo", "/fo"])
        .arg(&out)
        .arg("assets/app.rc")
        .status()
        .expect("install the Windows SDK or set SOCD_RC");
    assert!(status.success(), "Windows resource compilation failed");
    println!("cargo:rustc-link-arg={}", out.display());
    println!("cargo:rustc-link-arg=/MANIFEST:NO");
    println!("cargo:rustc-link-arg=/Brepro");
}
