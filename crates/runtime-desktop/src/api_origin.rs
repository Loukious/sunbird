//! The Canary API plugin: Discord builds its endpoints for another release
//! channel, so its requests go to that channel's host.

use std::{
   path::Path,
   sync::OnceLock,
};

use phoenix_hook::image::Image;
use phoenix_runtime::Chosen;

const PLUGIN: &str = "canary-api";
const PTB: u8 = 1;
const CANARY: u8 = 2;

type Endpoints = unsafe extern "C" fn(*mut u8, u8) -> *mut u8;

static ORIGINAL: OnceLock<(Endpoints, u8)> = OnceLock::new();

/// Runs before Discord builds its endpoints, which it does once.
pub fn install(image: &Image<'static>, home: &Path) {
   if !phoenix_runtime::js::installed_plugin_enabled(home, PLUGIN) {
      return;
   }
   let channel = match phoenix_runtime::js::installed_plugin_choice(home, PLUGIN, "server") {
      Some(Chosen::Text(server)) if server == "ptb" => PTB,
      _ => CANARY,
   };
   let found = match phoenix_sigs::desktop_api_origin::endpoints(image) {
      Ok(found) => found,
      Err(err) => return log::warn!("canary api: {err}"),
   };
   // SAFETY: runs before Discord's threads, and the detour takes the builder's
   // return slot and channel.
   if let Some(original) = unsafe {
      crate::hook::<Endpoints>(image, found, endpoints as *const () as usize, "canary api")
   } {
      let _ = ORIGINAL.set((original, channel));
      log::info!("canary api: using release channel {channel}'s API host");
   }
}

extern "C" fn endpoints(out: *mut u8, _channel: u8) -> *mut u8 {
   let &(original, channel) = ORIGINAL.wait();
   // SAFETY: forwards the return slot with another channel from the table the
   // locator read.
   unsafe { original(out, channel) }
}
