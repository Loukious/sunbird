//! Better Screenshare's controls: the quality Discord asks its media engine
//! for, and what [`crate::media_engine`] changes inside it.

use std::{
   mem::MaybeUninit,
   sync::OnceLock,
};

use phoenix_hook::{
   image::Image,
   x86::redirect_call,
};
use phoenix_sigs::desktop_stream_quality;

use crate::media_engine::{
   self as engine,
   load,
   settings,
   store,
};

type SerializeQuality = unsafe extern "C" fn(*mut u8, *const [i32; 7], *mut u8) -> *mut u8;

static VIDEO: OnceLock<(SerializeQuality, desktop_stream_quality::VideoQuality)> = OnceLock::new();

pub fn install(image: &Image<'static>) {
   if let Err(err) = install_video(image) {
      log::warn!("screen share options: {err}");
   }
}

fn install_video(image: &Image<'static>) -> Result<(), String> {
   let found = desktop_stream_quality::outgoing_video(image)?;
   // SAFETY: the stream request borrows a DesktopVideoQuality at this call.
   // Other callers of the serializer keep their original settings.
   unsafe {
      redirect_call(
         image,
         found.call,
         found.serialize,
         serialize_video as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   // SAFETY: the locator checks the original Win64 arguments and return slot.
   let original = unsafe { std::mem::transmute::<usize, SerializeQuality>(found.serialize) };
   let _ = VIDEO.set((original, found));
   log::info!("screen share options: installed native quality hook");
   Ok(())
}

pub fn video_available() -> bool {
   VIDEO.get().is_some() || engine::has(engine::SENDER)
}

pub fn configure_video(enabled: bool, minimum: u32, target: u32, maximum: u32, fps: u32) -> bool {
   if !enabled {
      reset_video();
      return true;
   }
   if !video_available()
      || minimum < 100
      || !(minimum..=maximum).contains(&target)
      || maximum > 20_000
      || fps > 120
   {
      return false;
   }
   let settings = settings();
   store(&settings.video_fps, fps);
   store(&settings.video_minimum, minimum * 1000);
   store(&settings.video_target, target * 1000);
   store(&settings.video_maximum, maximum * 1000);
   true
}

pub fn reset_video() {
   let settings = settings();
   for value in [
      &settings.video_minimum,
      &settings.video_target,
      &settings.video_maximum,
      &settings.video_fps,
   ] {
      store(value, 0);
   }
}

pub fn encoder_available() -> bool {
   engine::has(engine::SENDER)
}

pub fn configure_encoder(target_kbps: u32, cap_kbps: u32) {
   if target_kbps <= 20_000 && cap_kbps <= 20_000 {
      store(&settings().encoder_target, target_kbps * 1000);
      store(&settings().encoder_cap, cap_kbps * 1000);
   }
}

pub fn set_keyframe_interval(interval_ms: u32) {
   if interval_ms == 0 || (500..=30_000).contains(&interval_ms) {
      store(&settings().keyframe_ms, interval_ms);
   }
}

pub fn frame_drop_available() -> bool {
   engine::has(engine::FRAME_DROP)
}

pub fn set_frame_drop(bypass: bool) {
   store(&settings().keep_frames, u32::from(bypass));
}

pub fn pacer_available() -> bool {
   engine::has(engine::PACER)
}

pub fn set_pacer_drain(mbps: u32) {
   if matches!(mbps, 0 | 5 | 10 | 15 | 20) {
      store(&settings().pacer_mbps, mbps);
   }
}

pub fn audio_available() -> bool {
   engine::has(engine::OPUS)
}

pub fn configure_audio(kbps: u32, channels: &str) -> bool {
   if !matches!(kbps, 0 | 48 | 64 | 96 | 128 | 160 | 192 | 256 | 320 | 384) {
      return false;
   }
   let channels = match channels {
      "auto" => 0,
      "mono" => 1,
      "stereo" => 2,
      _ => return false,
   };
   store(&settings().shared_kbps, kbps);
   store(&settings().shared_channels, channels);
   true
}

pub fn reset() {
   reset_video();
   configure_encoder(0, 0);
   set_keyframe_interval(0);
   set_frame_drop(false);
   set_pacer_drain(0);
   configure_audio(0, "auto");
}

extern "C" fn serialize_video(
   out: *mut u8,
   quality: *const [i32; 7],
   serializer: *mut u8,
) -> *mut u8 {
   let (original, fields) = VIDEO.wait();
   let settings = settings();
   let rate = |value| i32::try_from(load(value)).unwrap_or(0);
   let maximum = rate(&settings.video_maximum);
   // SAFETY: the serializer synchronously borrows a verified seven-word value.
   // Override a copy so neither the caller's preset nor its resolution changes.
   unsafe {
      // An engine with the hooks gets Discord's own quality, which it needs
      // when the custom one is turned off.
      if maximum == 0 || engine::sets_quality() {
         return original(out, quality, serializer);
      }
      // The degradation mode may leave padding in the first word.
      let mut local = quality.cast::<[MaybeUninit<i32>; 7]>().read_unaligned();
      // The engine takes the selected preset as its limit.
      let ceiling = local[fields.maximum].assume_init();
      let maximum = if ceiling > 0 { maximum.min(ceiling) } else { maximum };
      let fps = rate(&settings.video_fps).min(local[fields.fps].assume_init());
      local[fields.minimum].write(rate(&settings.video_minimum).min(maximum));
      local[fields.target].write(rate(&settings.video_target).min(maximum));
      local[fields.maximum].write(maximum);
      if fps > 0 {
         local[fields.fps].write(fps);
      }
      original(out, (&raw const local).cast(), serializer)
   }
}
