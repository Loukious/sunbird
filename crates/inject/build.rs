//! Embeds the Windows release payload when `SUNBIRD_BUNDLE_DIR` is set.

use std::{
   env,
   fs,
   path::PathBuf,
};

fn main() {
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
         format!(
            "const BUNDLE: Option<Bundle> = Some(Bundle {{ loader: {}, plugin: {}, license: {} \
             }});",
            file("phoenix.local.dll"),
            file("fakenitro.js"),
            file("LICENSE.txt"),
         )
      },
   );
   let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
   fs::write(out.join("bundle.rs"), source).expect("writing the Windows bundle");
}
