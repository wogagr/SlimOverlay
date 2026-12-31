use std::env;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::Command;

fn find_windows_kits_rc() -> Option<PathBuf> {
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86") => "x86",
        Ok("aarch64") => "arm64",
        _ => "x64",
    };

    let mut roots = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Ok(v) = env::var(var) {
            let p = PathBuf::from(v);
            if !roots.contains(&p) {
                roots.push(p);
            }
        }
    }
    for fallback in [r"C:\Program Files (x86)", r"C:\Program Files"] {
        let p = PathBuf::from(fallback);
        if !roots.contains(&p) {
            roots.push(p);
        }
    }

    for root in &roots {
        let bin_dir = root.join(r"Windows Kits\10\bin");
        if let Ok(entries) = std::fs::read_dir(&bin_dir) {
            let mut versions: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            versions.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
            for ver_dir in versions {
                let candidate = ver_dir.join(arch).join("rc.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
            let unversioned = bin_dir.join(arch).join("rc.exe");
            if unversioned.is_file() {
                return Some(unversioned);
            }
        }

        let kit81 = root.join(r"Windows Kits\8.1\bin").join(arch).join("rc.exe");
        if kit81.is_file() {
            return Some(kit81);
        }
    }

    None
}

fn run_rc(rc_path: &std::ffi::OsStr, res_path: &PathBuf) -> std::io::Result<std::process::ExitStatus> {
    Command::new(rc_path)
        .args([
            "/nologo",
            "/fo",
            res_path.to_str().unwrap(),
            "assets/app.rc",
        ])
        .status()
}

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let res_path = out_dir.join("app.res");

    let status = match run_rc(std::ffi::OsStr::new("rc.exe"), &res_path) {
        Err(e) if e.kind() == ErrorKind::NotFound => match find_windows_kits_rc() {
            Some(found) => run_rc(found.as_os_str(), &res_path),
            None => Err(e),
        },
        other => other,
    };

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
