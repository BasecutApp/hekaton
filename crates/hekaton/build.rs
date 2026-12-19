use std::process::Command;

/// Says on the file what it is: a Windows version resource (company, product, description,
/// version, file names, copyright) and an application manifest (runs as the invoking user;
/// the daemon gets elevation from its scheduled task, never from the file). DPI awareness is
/// left out on purpose: hekaton-win sets it at run time and a manifest entry would block that.
/// Only when the target is Windows; Mac and Linux builds skip it.
fn windows_resources() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("out dir"));
    let version = std::env::var("CARGO_PKG_VERSION").expect("package version");
    let mut parts: Vec<u16> = version
        .split(['.', '-', '+'])
        .take(3)
        .map(|p| p.parse().unwrap_or(0))
        .collect();
    parts.resize(4, 0);
    let numeric = parts
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let manifest = out.join("hekaton.manifest");
    std::fs::write(&manifest, MANIFEST).expect("write manifest");
    let manifest = manifest.display().to_string().replace('\\', "/");
    for (bin, description) in [
        (
            "hekaton",
            "Hekaton: lets an AI assistant use this computer's screen, mouse and keyboard",
        ),
        ("hekatond", "Hekaton background service"),
    ] {
        let rc = format!(
            "1 VERSIONINFO\n\
             FILEVERSION {numeric}\n\
             PRODUCTVERSION {numeric}\n\
             FILEFLAGSMASK 0x3F\n\
             FILEFLAGS 0x0\n\
             FILEOS 0x40004\n\
             FILETYPE 0x1\n\
             FILESUBTYPE 0x0\n\
             BEGIN\n\
             BLOCK \"StringFileInfo\"\n\
             BEGIN\n\
             BLOCK \"040904B0\"\n\
             BEGIN\n\
             VALUE \"CompanyName\", \"BasecutApp\"\n\
             VALUE \"ProductName\", \"Hekaton\"\n\
             VALUE \"FileDescription\", \"{description}\"\n\
             VALUE \"FileVersion\", \"{version}\"\n\
             VALUE \"ProductVersion\", \"{version}\"\n\
             VALUE \"InternalName\", \"{bin}\"\n\
             VALUE \"OriginalFilename\", \"{bin}.exe\"\n\
             VALUE \"LegalCopyright\", \"Copyright (c) 2026 Hekaton contributors. MIT License.\"\n\
             END\n\
             END\n\
             BLOCK \"VarFileInfo\"\n\
             BEGIN\n\
             VALUE \"Translation\", 0x409, 1200\n\
             END\n\
             END\n\
             1 24 \"{manifest}\"\n"
        );
        let path = out.join(format!("{bin}.rc"));
        std::fs::write(&path, rc).expect("write resource script");
        embed_resource::compile_for(&path, [bin], embed_resource::NONE)
            .manifest_required()
            .expect("compile the Windows version resource");
    }
}

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="BasecutApp.Hekaton" version="1.0.0.0"/>
  <description>Hekaton</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <!-- Windows 10 and 11 -->
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
</assembly>
"#;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn main() {
    println!("cargo:rerun-if-env-changed=HANDS_SOURCE_COMMIT");
    println!("cargo:rerun-if-env-changed=HANDS_SOURCE_DIRTY");
    for path in [
        "src",
        "Cargo.toml",
        "../../Cargo.toml",
        "../hekaton-core/src",
        "../hekaton-win/src",
        "../hekaton-mac/src",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    // A worktree's .git is a pointer file. Ask Git for the actual metadata paths.
    for name in ["HEAD", "index", "refs/heads/main"] {
        if let Some(path) = git(&["rev-parse", "--git-path", name]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    if let Some(reference) = git(&["symbolic-ref", "-q", "HEAD"])
        && let Some(path) = git(&["rev-parse", "--git-path", &reference])
    {
        println!("cargo:rerun-if-changed={path}");
    }
    let commit = std::env::var("HANDS_SOURCE_COMMIT")
        .ok()
        .or_else(|| git(&["rev-parse", "HEAD"]))
        .unwrap_or_else(|| "unknown".into());
    let dirty = std::env::var("HANDS_SOURCE_DIRTY").ok().unwrap_or_else(|| {
        git(&["status", "--porcelain", "--untracked-files=normal"])
            .map_or_else(|| "unknown".into(), |s| (!s.is_empty()).to_string())
    });
    println!("cargo:rustc-env=HANDS_SOURCE_COMMIT={commit}");
    println!("cargo:rustc-env=HANDS_SOURCE_DIRTY={dirty}");
    println!(
        "cargo:rustc-env=HANDS_BUILD_TARGET={}",
        std::env::var("TARGET").unwrap_or_default()
    );
    windows_resources();
}
