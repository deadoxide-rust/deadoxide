//! The main thread's stack on Windows: the linker's default is 1 MiB, and `--menu` makes the world scene inside the
//! window's event handler (menu::run), deeper than `main` itself, which overflowed it. Linux's main thread takes its
//! stack from the process limit (8 MiB by default), not from the linker.
fn main() {
    const STACK: u32 = 64 * 1024 * 1024;
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os == "windows" {
        if env == "msvc" {
            println!("cargo:rustc-link-arg-bins=/STACK:{STACK}");
            // Windows' segment heap: the default one keeps more of what a load and a walk freed
            let manifest =
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("windows.manifest");
            println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
            println!(
                "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
                manifest.display()
            );
            println!("cargo:rerun-if-changed=windows.manifest");
        } else {
            println!("cargo:rustc-link-arg-bins=-Wl,--stack,{STACK}");
        }
    }
    #[cfg(feature = "fmod")]
    if os == "windows" && env == "msvc" {
        fmod_import_libs();
    }
    println!("cargo:rerun-if-changed=build.rs");
}

/// The `fmod` feature (src/sound.rs): libfmod links `fmod_vc` and `fmodstudio_vc`, which the game does not ship.
/// Make both import libraries from `fmod_exports.txt` (`lib.exe /def`: names only, no game file is read), and
/// delay-load the two DLLs, so the program starts without them and src/sound.rs loads the game's own copies (or
/// stays silent when they are missing).
#[cfg(feature = "fmod")]
fn fmod_import_libs() {
    use std::path::PathBuf;
    println!("cargo:rerun-if-changed=fmod_exports.txt");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let target = std::env::var("TARGET").expect("TARGET");
    let names = std::fs::read_to_string("fmod_exports.txt").expect("fmod_exports.txt");
    let mut core = String::from("LIBRARY fmod.dll\nEXPORTS\n");
    let mut studio = String::from("LIBRARY fmodstudio.dll\nEXPORTS\n");
    for n in names.lines().map(str::trim) {
        if n.is_empty() || n.starts_with('#') {
            continue;
        }
        let def = if n.starts_with("FMOD_Studio_") {
            &mut studio
        } else {
            &mut core
        };
        def.push_str("    ");
        def.push_str(n);
        def.push('\n');
    }
    for (def, lib) in [(core, "fmod_vc"), (studio, "fmodstudio_vc")] {
        let d = out.join(format!("{lib}.def"));
        std::fs::write(&d, def).expect("write .def");
        let mut cmd =
            cc::windows_registry::find(&target, "lib.exe").expect("lib.exe of the MSVC toolchain");
        let st = cmd
            .arg(format!("/def:{}", d.display()))
            .arg("/machine:x64")
            .arg("/nologo")
            .arg(format!("/out:{}", out.join(format!("{lib}.lib")).display()))
            .status()
            .expect("run lib.exe");
        assert!(st.success(), "lib.exe failed for {lib}");
    }
    println!("cargo:rustc-link-search=native={}", out.display());
    for dll in ["fmod.dll", "fmodstudio.dll"] {
        println!("cargo:rustc-link-arg=/DELAYLOAD:{dll}");
    }
    println!("cargo:rustc-link-arg=delayimp.lib");
}
