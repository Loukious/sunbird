//! Local stream-quality selection in Desktop Phoenix.

use std::sync::{
   OnceLock,
   atomic::{
      AtomicBool,
      Ordering,
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::desktop_stream_quality;

type Check = unsafe extern "C" fn(*const u8, u8, u8, u8, u32, u32) -> bool;

/// Explicit resolution/FPS, as opposed to a named stream preset.
const CUSTOM: u8 = 2;
/// The value of the predicate's first argument after the settings reference
/// when the stream is in a guild with a boost tier.
const GUILD_PRESENT: u8 = 1;

static CHECK: OnceLock<(Check, u8)> = OnceLock::new();
static UNLOCKED: AtomicBool = AtomicBool::new(false);

pub fn install(image: &Image<'static>) {
   let found = match desktop_stream_quality::locate(image) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("stream quality: {err}");
         return;
      },
   };
   let prologue = desktop_stream_quality::PROLOGUE;
   // SAFETY: this runs before Discord's threads and the detour uses the
   // predicate's Win64 ABI.
   let trampoline = match unsafe {
      image.hook_entry(
         found.check,
         prologue.pattern,
         prologue.len,
         can_select as *const () as usize,
      )
   } {
      Ok(trampoline) => trampoline,
      Err(err) => {
         log::warn!("stream quality: {err}");
         return;
      },
   };
   // SAFETY: the trampoline replays the whole prologue before resuming the
   // original predicate.
   let original = unsafe { std::mem::transmute::<usize, Check>(trampoline) };
   let _ = CHECK.set((original, found.max_tier));
   log::info!("stream quality: hooked @ {:#x}", found.check);
}

pub fn available() -> bool {
   CHECK.get().is_some()
}

pub fn unlock(on: bool) {
   UNLOCKED.store(on, Ordering::Release);
}

extern "C" fn can_select(
   settings: *const u8,
   guild: u8,
   tier: u8,
   mode: u8,
   resolution: u32,
   fps: u32,
) -> bool {
   let &(original, max_tier) = CHECK.wait();
   // SAFETY: both calls use the host's live settings reference. The retry
   // changes only the native predicate's boost inputs, so the built-in table
   // still decides which combinations the client supports.
   unsafe {
      original(settings, guild, tier, mode, resolution, fps)
         || (UNLOCKED.load(Ordering::Acquire)
            && mode == CUSTOM
            && resolution != 0
            && original(settings, GUILD_PRESENT, max_tier, mode, resolution, fps))
   }
}
