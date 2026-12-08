//! Checks the running Discord against the recommended build and the patches
//! installed at startup. Recovery reports failures in the core patches.

use std::cmp::Ordering;

use crate::{
   discord_pins,
   health::{
      self,
      PatchHealth,
   },
   notices::{
      self,
      Notice,
   },
};

/// Discord's warning yellow.
const WARNING: u32 = 0xFFF0_B232;

/// Offers a Discord update or reports missing features on an unlisted build.
/// Blocks on the network, so it runs off Discord's threads.
pub fn check() {
   #[cfg(target_os = "linux")]
   record_appimage();
   // Prerelease asks for its own pin, whatever stable offered before.
   if crate::channel_gate::on_prerelease() {
      crate::channel_gate::check_on_start();
      return;
   }
   #[cfg(any(windows, target_os = "linux"))]
   if crate::discord_update::offer_on_start() {
      return;
   }
   let Some(installed) = installed() else {
      log::info!("discord version: cannot read this Discord's version");
      return;
   };
   let pins = match discord_pins::last().map_or_else(discord_pins::fetch, Ok) {
      Ok(pins) => pins,
      Err(err) => {
         log::info!("discord version check: {err}");
         return;
      },
   };
   if pins.is_tested(&installed) {
      return;
   }
   let Some(supported) = pins.tested().first().map(|&version| version.to_owned()) else {
      return;
   };
   let Some((title, body)) = build_notice(&installed, &supported, &health::snapshot()) else {
      return;
   };
   log::warn!("discord version: {title}. {body}");
   if !phoenix_runtime::first_time("discord-build-notice", &format!("{installed}/{supported}")) {
      return;
   }
   // Stays until closed: a five second banner at startup goes unread.
   let notice = Notice {
      source:    "Sunbird".to_owned(),
      title:     title.to_owned(),
      body:      Some(body.clone()),
      accent:    Some(WARNING),
      duration:  None,
      pressable: false,
      picture:   None,
      actions:   Vec::new(),
   };
   if notices::show(notice).is_none() {
      phoenix_ui_desktop::notify(title, Some(&body));
   }
}

fn build_notice(
   installed: &str,
   recommended: &str,
   patches: &PatchHealth,
) -> Option<(&'static str, String)> {
   if !patches.critical_failures().is_empty() {
      return None;
   }
   if compare(installed, recommended) == Some(Ordering::Less) {
      let advice = if cfg!(any(windows, target_os = "linux")) {
         "Update it from Sunbird's Updater tab in User Settings."
      } else {
         "Update Discord."
      };
      return Some((
         "Discord is older than Sunbird's recommended build",
         format!("Running {installed}, the recommended build is {recommended}. {advice}"),
      ));
   }
   (!patches.feature_failures().is_empty()).then(|| {
      (
         "Sunbird is running with limited features",
         format!(
            "Discord {installed} passed Sunbird's startup checks. Some optional patches could not \
             load."
         ),
      )
   })
}

/// Records the `AppImage`'s build for the launcher, which can't read it from
/// inside the image: `<size>-<mtime> <build>` (`stat -c %s-%Y`), so a
/// replaced image never passes for this one.
#[cfg(target_os = "linux")]
fn record_appimage() {
   use std::time::UNIX_EPOCH;

   let Some(image) = std::env::var_os("APPIMAGE") else {
      return;
   };
   let (Some(build), Some(state)) = (appimage_version(), phoenix_runtime::state()) else {
      return;
   };
   let Some(stamp) = std::fs::metadata(&image).ok().and_then(|meta| {
      let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
      Some(format!("{}-{}", meta.len(), modified.as_secs()))
   }) else {
      return;
   };
   let line = format!("{stamp} {build}\n");
   let path = state.home.join("discord-build");
   if std::fs::read_to_string(&path).ok().as_deref() != Some(line.as_str())
      && let Err(err) = std::fs::write(&path, line)
   {
      log::info!("discord version: {}: {err}", path.display());
   }
}

/// Orders dotted versions part by part, `None` when either is not one.
fn compare(installed: &str, supported: &str) -> Option<Ordering> {
   let parts = |version: &str| {
      version
         .split('.')
         .map(|part| part.parse::<u32>().ok())
         .collect::<Option<Vec<_>>>()
   };
   Some(parts(installed)?.cmp(&parts(supported)?))
}

/// The `AppImage`'s version, from the desktop entry its runtime mounts at
/// `APPDIR`, or the version `scripts/install-discord.sh` recorded.
#[cfg(target_os = "linux")]
pub fn installed() -> Option<String> {
   appimage_version().or_else(crate::discord_update::managed_version)
}

#[cfg(target_os = "linux")]
fn appimage_version() -> Option<String> {
   let dir = std::env::var_os("APPDIR")?;
   std::fs::read_dir(dir)
      .ok()?
      .flatten()
      .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "desktop"))
      .find_map(|entry| {
         std::fs::read_to_string(entry.path())
            .ok()?
            .lines()
            .find_map(|line| {
               line
                  .strip_prefix("X-AppImage-Version=")
                  .map(|version| version.trim().to_owned())
            })
      })
}

/// The exe's version, from its version resource's `FileVersion` string.
#[cfg(windows)]
pub fn installed() -> Option<String> {
   let exe = std::env::current_exe().ok()?;
   crate::version_info::of(&exe).map(|version| crate::version_info::display(&version))
}

/// Phoenix stores the release and build number in its app bundle.
#[cfg(target_os = "macos")]
pub fn installed() -> Option<String> {
   #[derive(serde::Deserialize)]
   struct Bundle {
      #[serde(rename = "CFBundleShortVersionString")]
      release: String,
      #[serde(rename = "CFBundleVersion")]
      build:   String,
   }

   let exe = std::env::current_exe().ok()?;
   let plist = exe.parent()?.parent()?.join("Info.plist");
   let output = std::process::Command::new("/usr/bin/plutil")
      .args(["-convert", "json", "-o", "-", "--"])
      .arg(plist)
      .output()
      .ok()?;
   if !output.status.success() {
      return None;
   }
   let bundle: Bundle = serde_json::from_slice(&output.stdout).ok()?;
   // Package 2.0.2 and later carry the whole version in the build number
   // (2.0.100825 in both), as `sunbird-macos.sh` reads it too.
   Some(if bundle.build.contains('.') {
      bundle.build
   } else {
      format!("{}.{}", bundle.release, bundle.build)
   })
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn orders_versions() {
      assert_eq!(compare("0.1.0.2229", "0.1.0.2334"), Some(Ordering::Less));
      assert_eq!(compare("0.1.0.2334", "0.1.0.2334"), Some(Ordering::Equal));
      assert_eq!(compare("0.1.1.0", "0.1.0.2334"), Some(Ordering::Greater));
      assert_eq!(compare("2.0.100825", "0.1.0.2498"), Some(Ordering::Greater));
      assert_eq!(compare("2.0.131072", "2.0.100825"), Some(Ordering::Greater));
      assert_eq!(compare("0.1.0-dev", "0.1.0.2334"), None);
   }

   #[test]
   fn reports_patch_failures_instead_of_rejecting_a_newer_build() {
      let mut patches = PatchHealth {
         patches: vec![health::Patch {
            name:  "settings",
            kind:  health::Kind::Critical,
            error: None,
         }],
      };
      let (installed, recommended) = ("2.0.100901", "0.1.0.2498");
      assert!(build_notice(installed, recommended, &patches).is_none());
      patches.patches.push(health::Patch {
         name:  "color_themes",
         kind:  health::Kind::Feature,
         error: Some("publisher changed".to_owned()),
      });
      assert_eq!(
         build_notice(installed, recommended, &patches).map(|(title, _)| title),
         Some("Sunbird is running with limited features")
      );
      patches.patches[0].error = Some("settings unavailable".to_owned());
      assert!(build_notice(installed, recommended, &patches).is_none());
   }
}
