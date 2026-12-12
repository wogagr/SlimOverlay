use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let res_path = out_dir.join("app.res");

    let status = Command::new("rc.exe")
        .args([
            "/nologo",
            "/fo",
            res_path.to_str().unwrap(),
            "assets/app.rc",
        ])
        .status();

    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        }
        Ok(s) => {
            panic!("rc.exe failed with exit code {:?}", s.code());
        }
        Err(e) => {
            println!("cargo:warning=Could not run rc.exe to embed icon: {}", e);
        }
    }
}
