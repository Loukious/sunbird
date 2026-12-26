//! Embeds the Windows launcher resources and optional release payload when `SUNBIRD_BUNDLE_DIR` is set.

use std::{
   env,
   fs,
   path::PathBuf,
};

#[path = "../loader/winres.rs"] mod winres;
#[path = "../update_site.rs"] mod update_site;

/// Runs without elevation, and tells Windows it knows Windows 10, so no
/// compatibility shims apply. Common Controls 6 has the task dialog that asks
/// which of several Discord installs to start.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>
"#;

fn main() {
   let managed = update_site::configure();
   winres::embed(
      winres::Kind::App,
      "sunbird.exe",
      "Sunbird launcher for Discord Phoenix",
      Some(MANIFEST),
   );
   embed_bundle(managed);
}

fn embed_bundle(managed: bool) {
   println!("cargo:rerun-if-env-changed=SUNBIRD_BUNDLE_DIR");
   let source = env::var_os("SUNBIRD_BUNDLE_DIR").map_or_else(
      || "const BUNDLE: Option<Bundle> = None;".to_owned(),
      |dir| {
         let dir = fs::canonicalize(dir).expect("resolving SUNBIRD_BUNDLE_DIR");
         let file = |name: &str| {
            let path = dir.join(name);
            assert!(path.is_file(), "missing bundle file {}", path.display());
            println!("cargo:rerun-if-changed={}", path.display());
            format!(
               "include_bytes!({:?})",
               path.to_str().expect("bundle path is UTF-8")
            )
         };
         let mut names = vec!["fakenitro.js"];
         if managed {
            names.extend(["voice-quality.js", "better-screenshare.js", "canary-api.js"]);
         }
         let plugins = names
            .into_iter()
            .map(|name| format!("({name:?}, {})", file(name)))
            .collect::<Vec<_>>()
            .join(", ");
         format!(
            "const BUNDLE: Option<Bundle> = Some(Bundle {{ loader: {}, plugins: &[{plugins}], license: {} }});",
            file(if managed { "phoenix.dll" } else { "phoenix.local.dll" }),
            file("LICENSE.txt"),
         )
      },
   );
   let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
   fs::write(out.join("bundle.rs"), source).expect("writing the Windows bundle");
}
