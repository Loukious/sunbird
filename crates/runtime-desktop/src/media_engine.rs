//! Controls inside Discord's media engine, `discord_media_core.dll`.
//!
//! Discord runs it in its own process or in `discord_media.exe`, as it picks
//! for the account. The first is patched as Discord loads the library. For the
//! second, [`crate::restart`]'s process hook starts that process with Sunbird
//! in it, where [`run_in_engine`] patches the library. Either way no engine
//! thread runs yet. The settings are in a page both processes share, so a
//! change applies to a call or stream already running.

mod process;
mod sender;
mod sound;

use std::{
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicU32,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::media_engine as sigs;
pub use process::is_engine;

/// What both processes see. Every value is a number the engine's side checks,
/// and 0 leaves Discord's own.
#[derive(Default)]
#[repr(C)]
pub struct Settings {
   /// The controls the engine's process installed, with [`READY`] once it has.
   installed:              AtomicU32,
   /// Bits per second, all 0 while the custom quality is off.
   pub video_minimum:      AtomicU32,
   pub video_target:       AtomicU32,
   pub video_maximum:      AtomicU32,
   pub video_fps:          AtomicU32,
   pub encoder_target:     AtomicU32,
   pub encoder_cap:        AtomicU32,
   pub keyframe_ms:        AtomicU32,
   pub keep_frames:        AtomicU32,
   pub pacer_mbps:         AtomicU32,
   pub shared_kbps:        AtomicU32,
   pub shared_channels:    AtomicU32,
   pub voice_kbps:         AtomicU32,
   pub voice_stereo:       AtomicU32,
   pub skip_high_pass:     AtomicU32,
   pub microphone_gain:    AtomicU32,
}

pub(crate) const SENDER: u32 = 1;
pub(crate) const FRAME_DROP: u32 = 1 << 1;
pub(crate) const PACER: u32 = 1 << 2;
pub(crate) const OPUS: u32 = 1 << 3;
pub(crate) const DOWNMIX: u32 = 1 << 4;
pub(crate) const MICROPHONE: u32 = 1 << 5;
const READY: u32 = 1 << 31;

static SETTINGS: OnceLock<&'static Settings> = OnceLock::new();
/// The controls this build's engine has.
static FOUND: OnceLock<u32> = OnceLock::new();

pub(crate) fn settings() -> &'static Settings {
   SETTINGS.get_or_init(|| Box::leak(Box::default()))
}

/// Whether this build's engine has every control in `controls`.
pub(crate) fn has(controls: u32) -> bool {
   found() & controls == controls
}

fn found() -> u32 {
   FOUND.get().copied().unwrap_or_default()
}

/// Whether the running engine applies the custom screen-share quality itself.
pub(crate) fn sets_quality() -> bool {
   settings().installed.load(Ordering::Acquire) & SENDER != 0
}

pub(crate) fn load(value: &AtomicU32) -> u32 {
   value.load(Ordering::Relaxed)
}

pub(crate) fn store(value: &AtomicU32, new: u32) {
   value.store(new, Ordering::Relaxed);
}

/// Shares the settings page and finds this build's controls, in Discord's own
/// process.
pub(crate) fn install() {
   match process::share_settings() {
      Ok(shared) => {
         let _ = SETTINGS.set(shared);
      },
      Err(err) => {
         let _ = FOUND.set(0);
         return log::warn!("media engine: {err}");
      },
   }
   let found = process::with_library(|image| {
      let mut controls = 0;
      for (control, name, found) in [
         (SENDER, "stream sender", sigs::sender(image).err()),
         (FRAME_DROP, "frame dropper", sigs::frame_drop(image).err()),
         (PACER, "pacer", sigs::pacer(image).err()),
         (OPUS, "opus", sigs::opus(image).err()),
         (DOWNMIX, "downmix", sigs::downmix(image).err()),
         (MICROPHONE, "microphone", sigs::microphone(image).err()),
      ] {
         match found {
            None => controls |= control,
            Some(err) => log::warn!("media engine {name}: {err}"),
         }
      }
      controls
   });
   let found = found.unwrap_or_else(|err| {
      log::warn!("media engine: {err}");
      0
   });
   let _ = FOUND.set(found);
   if found != 0
      && let Err(err) = process::on_library_load(patch_here)
   {
      log::warn!("media engine: {err}");
   }
}

/// Patches the engine Discord just loaded into its own process.
fn patch_here() {
   let installed = patch();
   settings().installed.store(installed, Ordering::Release);
   report(installed);
}

fn report(installed: u32) {
   let missing = found() & !installed;
   if missing == 0 {
      log::info!("media engine: installed controls {:#x}", installed & !READY);
   } else {
      log::warn!("media engine: controls {missing:#x} did not install");
   }
}

/// An engine that keeps dying gets started without Sunbird, so a control that
/// breaks it costs a moment of a call and not every call.
fn may_enter() -> bool {
   const LAUNCHES: usize = 3;
   const WITHIN: Duration = Duration::from_mins(1);
   static RECENT: Mutex<Vec<Instant>> = Mutex::new(Vec::new());

   if found() == 0 {
      return false;
   }
   let mut recent = RECENT.lock().unwrap_or_else(PoisonError::into_inner);
   recent.retain(|launch| launch.elapsed() < WITHIN);
   recent.push(Instant::now());
   let allowed = recent.len() <= LAUNCHES;
   if !allowed {
      log::warn!("media engine: restarted too often, leaving Discord's as it is");
   }
   allowed
}

/// Whether the process Discord is about to start is the engine and gets
/// Sunbird. It then has to start suspended.
///
/// # Safety
///
/// `app` and `command` are null or NUL-terminated.
pub(crate) unsafe fn enters(app: *const u16, command: *const u16) -> bool {
   // SAFETY: forwarded from the caller.
   let engine = unsafe { process::starts_engine(app, command) };
   engine && may_enter()
}

/// Loads Sunbird into the suspended engine `info` describes.
///
/// # Safety
///
/// `info` is the `PROCESS_INFORMATION` a successful `CreateProcessW` filled.
pub(crate) unsafe fn enter(info: *const std::ffi::c_void) {
   settings().installed.store(0, Ordering::Release);
   // SAFETY: forwarded from the caller.
   if let Err(err) = unsafe { process::load_into(info.cast()) } {
      return log::warn!("media engine: Sunbird could not enter it: {err}");
   }
   let _ = std::thread::Builder::new()
      .name("sunbird-media-engine".to_owned())
      .spawn(|| {
         for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(100));
            let installed = settings().installed.load(Ordering::Acquire);
            if installed & READY != 0 {
               return report(installed);
            }
         }
         log::warn!("media engine: Sunbird did not start in it");
      });
}

/// Patches the engine, in its own process and before its main thread runs.
pub fn run_in_engine() {
   let Ok(shared) = process::open_settings() else {
      return;
   };
   let _ = SETTINGS.set(shared);
   shared.installed.store(patch(), Ordering::Release);
}

/// Patches the loaded library and returns the controls that installed, with
/// [`READY`].
fn patch() -> u32 {
   // SAFETY: the library stays loaded, and no engine thread runs yet.
   let images = unsafe { Image::loaded() };
   let Some(image) = images
      .into_iter()
      .find(|image| image.file_name().eq_ignore_ascii_case(sigs::LIBRARY))
   else {
      return READY;
   };
   let mut installed = READY;
   for (control, install) in [
      (SENDER, sender::install as fn(&Image<'static>) -> Result<(), String>),
      (FRAME_DROP, sender::install_frame_drop),
      (PACER, sender::install_pacer),
      (OPUS, sound::install_opus),
      (DOWNMIX, sound::install_downmix),
      (MICROPHONE, sound::install_microphone),
   ] {
      if matches!(std::panic::catch_unwind(|| install(&image)), Ok(Ok(()))) {
         installed |= control;
      }
   }
   installed
}

/// What a control changed in a running call or stream.
#[derive(Clone, Copy, Debug)]
enum Applied {
   ShareQuality,
   EncoderRate,
   KeyframeInterval,
   KeptFrames,
   PacerRate,
   VoiceRate,
   SharedAudio,
   StereoMicrophone,
   HighPassSkipped,
   MicrophoneGain,
}

/// Logs a control's first effect, so a log shows which ones reached a call.
fn note(applied: Applied) {
   static SEEN: AtomicU32 = AtomicU32::new(0);

   let bit = 1 << applied as u32;
   if SEEN.load(Ordering::Relaxed) & bit == 0 && SEEN.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
      log::info!("media engine: {applied:?} in use");
   }
}

/// Points the call at `site` to `detour` and returns its target as `F`.
///
/// # Safety
///
/// `detour` has the target's ABI, `F` is its function pointer type, and no
/// engine thread runs yet.
unsafe fn hook_call<F: Copy>(
   image: &Image<'static>,
   site: usize,
   detour: usize,
) -> Result<F, String> {
   // SAFETY: forwarded from the caller.
   unsafe { crate::hook_call(image, site, detour, "media engine") }
      .ok_or_else(|| format!("{site:#x} could not be hooked"))
}

/// [`hook_call`] for a function's entry.
///
/// # Safety
///
/// As for [`hook_call`].
unsafe fn hook<F: Copy>(image: &Image<'static>, at: usize, detour: usize) -> Result<F, String> {
   // SAFETY: forwarded from the caller.
   unsafe { crate::hook(image, at, detour, "media engine") }
      .ok_or_else(|| format!("{at:#x} could not be hooked"))
}

#[cfg(test)]
mod tests {
   use std::os::windows::ffi::OsStrExt as _;

   use windows_sys::Win32::System::LibraryLoader::{
      LOAD_WITH_ALTERED_SEARCH_PATH,
      LoadLibraryExW,
   };

   use super::*;

   /// Hooks the real engine: `SUNBIRD_MEDIA_ENGINE=<discord_media_core.dll>
   /// cargo test -p phoenix-runtime-desktop media_engine -- --ignored`.
   #[test]
   #[ignore = "needs Discord's media engine library"]
   fn every_control_installs_in_the_real_engine() {
      let path = std::env::var_os("SUNBIRD_MEDIA_ENGINE").expect("SUNBIRD_MEDIA_ENGINE");
      let missing = process::map_library(path.as_ref(), |image| {
         [
            sigs::sender(image).err(),
            sigs::frame_drop(image).err(),
            sigs::pacer(image).err(),
            sigs::opus(image).err(),
            sigs::downmix(image).err(),
            sigs::microphone(image).err(),
         ]
      });
      assert_eq!(missing.unwrap(), [const { None }; 6]);

      let path: Vec<u16> = path.encode_wide().chain([0]).collect();
      // SAFETY: a NUL-terminated path to a library that starts no threads
      // until its interface is asked for.
      let module = unsafe {
         LoadLibraryExW(
            path.as_ptr(),
            std::ptr::null_mut(),
            LOAD_WITH_ALTERED_SEARCH_PATH,
         )
      };
      assert!(!module.is_null(), "{}", std::io::Error::last_os_error());
      // SAFETY: the library stays loaded and idle.
      let image = unsafe { Image::loaded() }
         .into_iter()
         .find(|image| image.file_name().eq_ignore_ascii_case(sigs::LIBRARY))
         .unwrap();
      sender::install(&image).unwrap();
      sender::install_frame_drop(&image).unwrap();
      sender::install_pacer(&image).unwrap();
      sound::install_opus(&image).unwrap();
      sound::install_downmix(&image).unwrap();
      sound::install_microphone(&image).unwrap();
      sender::check_pacer(&image);
      sound::check_filter(&image);
   }
}
