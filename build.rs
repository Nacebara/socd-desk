use std::{env, path::PathBuf, process::Command};
fn run(cmd: &mut Command) {
    assert!(cmd.status().expect("Windows SDK / MSVC command not available").success(), "{cmd:?}");
}
fn main() {
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed=assets");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") { return; }
    assert_eq!(env::var("TARGET").unwrap(), "x86_64-pc-windows-msvc");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for name in ["platform", "ui", "bench"] {
        let obj = out.join(format!("{name}.obj"));
        run(Command::new("cl.exe").args(["/nologo","/c","/std:c++17","/O2","/MT","/EHsc","/utf-8","/W4","/DUNICODE","/D_UNICODE","/DNOMINMAX","/D_WIN32_WINNT=0x0A00"])
            .arg(format!("/Fo{}",obj.display())).arg(format!("native/{name}.cpp")));
        println!("cargo:rustc-link-arg={}",obj.display());
    }
    let res = out.join("app.res");
    run(Command::new("rc.exe").args(["/nologo","/fo"]).arg(&res).arg("assets/app.rc"));
    println!("cargo:rustc-link-arg={}",res.display());
    println!("cargo:rustc-link-arg=/MANIFEST:NO");
    for lib in ["user32","kernel32","gdi32","wtsapi32","shell32","advapi32","comctl32","dwmapi","uxtheme","ole32","avrt","uuid"] {
        println!("cargo:rustc-link-lib={lib}");
    }
}
