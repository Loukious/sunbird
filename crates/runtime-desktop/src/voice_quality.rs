//! Voice Quality's controls: what Discord asks its media engine for, and what
//! [`crate::media_engine`] changes inside it.

use std::sync::{
   OnceLock,
   atomic::{
      AtomicU32,
      Ordering,
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::desktop_voice as sigs;

use crate::media_engine::{
   self as engine,
   settings,
   store,
};

type SetBitrate = unsafe extern "C" fn(*mut u8, *mut u8, i32) -> *mut u8;
type SetFidelityCaps = unsafe extern "C" fn(*mut u8, u32, u32);
/// The audio codec, the video codec, their settings and whether to send
/// stereo.
type Codecs = [*const u8; 4];
type SerializeCodecs = unsafe extern "C" fn(*mut u8, *const Codecs, *mut u8) -> *mut u8;

static BITRATE_REQUEST: OnceLock<SetBitrate> = OnceLock::new();
static FIDELITY_REQUEST: OnceLock<SetFidelityCaps> = OnceLock::new();
static CODECS_REQUEST: OnceLock<SerializeCodecs> = OnceLock::new();
static OPTIONS: AtomicU32 = AtomicU32::new(0);

const RATE_48_KHZ: u32 = 1 << 16;
const MONO: u32 = 1 << 17;
const STEREO: u32 = 1 << 18;

#[derive(Clone, Copy)]
pub struct Controls {
   pub bitrate:      bool,
   /// Caps on the capture format, which the engine picks within.
   pub capture_caps: bool,
   /// A two-channel microphone reaches the call in stereo.
   pub stereo:       bool,
}

pub fn controls() -> Controls {
   let capture_caps = FIDELITY_REQUEST.get().is_some();
   Controls {
      bitrate: BITRATE_REQUEST.get().is_some() || engine::has(engine::OPUS),
      capture_caps,
      stereo: capture_caps && CODECS_REQUEST.get().is_some() && engine::has(engine::DOWNMIX),
   }
}

pub fn configure(kbps: u32, channels: &str, sample_rate: bool) -> bool {
   let available = controls();
   if !matches!(kbps, 0 | 128 | 192 | 256 | 384) || (kbps != 0 && !available.bitrate) {
      return false;
   }
   let channels = match channels {
      "auto" => 0,
      "stereo" if available.capture_caps => STEREO,
      "mono" if available.capture_caps => MONO,
      _ => return false,
   };
   if sample_rate && !available.capture_caps {
      return false;
   }
   let rate = if sample_rate { RATE_48_KHZ } else { 0 };
   OPTIONS.store(channels | rate | kbps, Ordering::Relaxed);
   store(&settings().voice_kbps, kbps);
   store(&settings().voice_stereo, u32::from(channels == STEREO));
   true
}

pub fn reset() {
   configure(0, "auto", false);
   set_high_pass(false);
   set_microphone_gain(0);
}

pub fn microphone_available() -> bool {
   engine::has(engine::MICROPHONE)
}

pub fn set_high_pass(bypass: bool) {
   store(&settings().skip_high_pass, u32::from(bypass));
}

pub fn set_microphone_gain(gain: u32) {
   if gain <= 10 {
      store(&settings().microphone_gain, gain);
   }
}

pub fn install(image: &Image<'static>) {
   // SAFETY: install runs before Discord starts. Each target's locator checks
   // its entry, and each detour forwards the native Win64 arguments.
   unsafe {
      request(
         image,
         "voice bitrate",
         sigs::bitrate_request(image),
         set_bitrate_request as *const () as usize,
         &BITRATE_REQUEST,
      );
      request(
         image,
         "voice capture caps",
         sigs::fidelity_request(image),
         set_fidelity_caps as *const () as usize,
         &FIDELITY_REQUEST,
      );
      request(
         image,
         "voice codecs",
         sigs::codecs_request(image),
         serialize_codecs as *const () as usize,
         &CODECS_REQUEST,
      );
   }
   let controls = controls();
   log::info!(
      "voice quality: bitrate={}, capture caps={}, stereo={}",
      controls.bitrate,
      controls.capture_caps,
      controls.stereo
   );
}

/// # Safety
///
/// Runs before Discord's threads, `detour` has the target's ABI, and `F` is its
/// function pointer type.
unsafe fn request<F: Copy>(
   image: &Image<'static>,
   what: &str,
   found: Result<usize, String>,
   detour: usize,
   original: &OnceLock<F>,
) {
   match found {
      Ok(target) => {
         // SAFETY: forwarded from the caller.
         if let Some(hooked) = unsafe { crate::hook(image, target, detour, what) } {
            let _ = original.set(hooked);
         }
      },
      Err(err) => log::warn!("{what}: {err}"),
   }
}

extern "C" fn set_bitrate_request(result: *mut u8, state: *mut u8, requested: i32) -> *mut u8 {
   let kbps = (OPTIONS.load(Ordering::Relaxed) & 0xFFFF) as u16;
   let rate = if kbps == 0 || requested <= 0 {
      requested
   } else {
      i32::from(kbps) * 1000
   };
   // SAFETY: the request builder validates and dispatches the requested
   // bitrate.
   unsafe { BITRATE_REQUEST.wait()(result, state, rate) }
}

extern "C" fn set_fidelity_caps(engine: *mut u8, sample_rate: u32, channels: u32) {
   let options = OPTIONS.load(Ordering::Relaxed);
   let rate = if options & RATE_48_KHZ != 0 {
      48_000
   } else {
      sample_rate
   };
   let channels = match options & (STEREO | MONO) {
      STEREO => 2,
      MONO => 1,
      _ => channels,
   };
   // SAFETY: preserves the incoming engine handle. The media engine chooses a
   // capture format supported by the device within the requested limits.
   unsafe { FIDELITY_REQUEST.wait()(engine, rate, channels) };
}

extern "C" fn serialize_codecs(
   out: *mut u8,
   codecs: *const Codecs,
   serializer: *mut u8,
) -> *mut u8 {
   static STEREO_SEND: [u8; 2] = [0, 1];

   let original = CODECS_REQUEST.wait();
   let options = OPTIONS.load(Ordering::Relaxed);
   // SAFETY: the serializer borrows four references for the call. The last is
   // to a `bool`, which this points at one that outlives it.
   unsafe {
      let mut codecs = codecs.read_unaligned();
      match options & (STEREO | MONO) {
         STEREO => codecs[3] = &raw const STEREO_SEND[1],
         MONO => codecs[3] = &raw const STEREO_SEND[0],
         _ => {},
      }
      original(out, &raw const codecs, serializer)
   }
}
