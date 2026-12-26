//! The Windows fork ships its launcher, loader, plugins and Discord pin together.

pub fn configure() -> bool {
   println!("cargo:rerun-if-env-changed=SUNBIRD_UPDATE_URL");
   if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
      && std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64")
   {
      let site = std::env::var("SUNBIRD_UPDATE_URL")
         .unwrap_or_else(|_| "https://loukious.github.io/sunbird/".to_owned());
      println!("cargo:rustc-env=SUNBIRD_UPDATE_URL={}/", site.trim_end_matches('/'));
      return true;
   }
   std::env::var_os("SUNBIRD_UPDATE_URL").is_some()
}
