use std::{env, io, path::PathBuf, process::Command};

// 找不到工具时尝试下一种工具链，编译错误则直接报告。
fn run(command: &mut Command) -> bool
{
    match command.current_dir("assets").status()
    {
        Ok(status) if status.success() => true,
        Err(err) if err.kind() == io::ErrorKind::NotFound => false,
        result => panic!("{command:?}: {result:?}"),
    }
}

fn main()
{
    println!("cargo:rerun-if-changed=assets/yaswor.rc");
    println!("cargo:rerun-if-changed=assets/yaswor.ico");
    println!("cargo:rerun-if-env-changed=WINDRES");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "windows" { return; }

    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let rc = out.join("yaswor.rc");
    let version = env!("CARGO_PKG_VERSION");
    let numeric = format!("{},{},{},0", env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"), env!("CARGO_PKG_VERSION_PATCH"));
    let source = include_str!("assets/yaswor.rc")
        .replace("@NUMERIC@", &numeric)
        .replace("@VERSION@", version);
    std::fs::write(&rc, source).expect("write Windows resource script");
    let res = out.join("yaswor.res");
    let obj = out.join("yaswor.obj");
    let msvc = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc";
    let windres = env::var_os("WINDRES").unwrap_or_else(|| "windres".into());
    if msvc || !run(Command::new(windres).arg("-i").arg(&rc).args(["-O", "coff", "-o"]).arg(&obj))
    {
        assert!(
            run(Command::new("llvm-rc").args(["/no-preprocess", "/fo"]).arg(&res).arg(&rc))
                || run(Command::new("rc.exe").args(["/nologo", "/fo"]).arg(&res).arg(&rc)),
            "Add windres (GNU), llvm-rc or Windows SDK rc.exe to PATH"
        );
        if !msvc
        {
            let machine = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str()
            {
                "x86_64" => "/machine:x64",
                "x86" => "/machine:x86",
                "aarch64" => "/machine:arm64",
                arch => panic!("Unsupported Windows architecture: {arch}"),
            };
            let output = format!("/out:{}", obj.display());
            assert!(
                ["llvm-cvtres", "cvtres.exe"].iter().any(|tool|
                    run(Command::new(tool).args([machine, &output]).arg(&res))),
                "Add llvm-cvtres or cvtres.exe to PATH"
            );
        }
    }
    let resource = if msvc { res } else { obj };
    println!("cargo:rustc-link-arg-bin=yaswor-md-reader={}", resource.display());
}
