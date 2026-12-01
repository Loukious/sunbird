//! Local overrides for Desktop Phoenix's outgoing voice configuration.

use std::sync::{
   OnceLock,
   atomic::{
      AtomicBool,
      AtomicU32,
      Ordering,
   },
};

use phoenix_hook::{
   image::Image,
   x86::redirect_call,
};
use phoenix_sigs::desktop_voice as sigs;

type SetBitrate = unsafe extern "C" fn(*mut u8, *mut u8, i32) -> *mut u8;
type SetOpusBitrate = unsafe extern "C" fn(*mut u8, u32);
type InitOpus = unsafe extern "C" fn(*mut u8, u32, u32, *const u8) -> *mut u8;
type SetCodecs = unsafe extern "C" fn(*mut u8, *mut u8, *mut u8, u64, u32);
type CaptureConfig = unsafe extern "C" fn(*mut u8, *const u8) -> *mut u8;
type ProcessFilter = unsafe extern "C" fn(*mut u8, *mut u8);
type FilterMono = unsafe extern "C" fn(*mut u8, *mut f32, usize);
type ProcessMicrophone = unsafe extern "C" fn(*mut u8, *mut u8, *mut u8, *const u8) -> *mut u8;
type InitCaptureFormat = unsafe extern "C" fn(*mut u8, *mut u8, usize, u32) -> *mut u8;

static BITRATE: OnceLock<SetBitrate> = OnceLock::new();
static OPUS_BITRATE: OnceLock<SetOpusBitrate> = OnceLock::new();
static OPUS_INIT: OnceLock<InitOpus> = OnceLock::new();
static CODECS: OnceLock<(SetCodecs, usize)> = OnceLock::new();
static CAPTURE: OnceLock<(CaptureConfig, sigs::Capture)> = OnceLock::new();
static OPTIONS: AtomicU32 = AtomicU32::new(0);
static FILTER_NODE: OnceLock<ProcessFilter> = OnceLock::new();
static FILTER_CAPTURE: OnceLock<ProcessFilter> = OnceLock::new();
static FILTER_MONO: OnceLock<FilterMono> = OnceLock::new();
static FILTER_READY: AtomicBool = AtomicBool::new(false);
static BYPASS_FILTER: AtomicBool = AtomicBool::new(false);
static INPUT_GAIN: OnceLock<(ProcessMicrophone, sigs::MicrophoneGain)> = OnceLock::new();
static CAPTURE_FORMAT: OnceLock<(InitCaptureFormat, usize)> = OnceLock::new();
static MICROPHONE_GAIN: AtomicU32 = AtomicU32::new(0);

const RATE_48_KHZ: u32 = 1 << 16;
const MONO: u32 = 1 << 17;
const STEREO: u32 = 1 << 18;

#[derive(Clone, Copy)]
pub struct Controls {
   pub bitrate:     bool,
   pub channels:    CaptureChannels,
   pub sample_rate: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureChannels {
   Unavailable,
   Mono,
   MonoAndStereo,
}

pub fn controls() -> Controls {
   let channels = if CODECS.get().is_none() || CAPTURE.get().is_none() {
      CaptureChannels::Unavailable
   } else if CAPTURE_FORMAT.get().is_some() {
      CaptureChannels::MonoAndStereo
   } else {
      CaptureChannels::Mono
   };
   Controls {
      bitrate: BITRATE.get().is_some() && OPUS_BITRATE.get().is_some() && OPUS_INIT.get().is_some(),
      channels,
      sample_rate: CAPTURE.get().is_some(),
   }
}

pub fn configure(kbps: u32, channels: &str, sample_rate: bool) -> bool {
   let available = controls();
   if !matches!(kbps, 0 | 128 | 192 | 256 | 384) || (kbps != 0 && !available.bitrate) {
      return false;
   }
   let channels = match channels {
      "auto" => 0,
      "stereo" if available.channels == CaptureChannels::MonoAndStereo => STEREO,
      "mono" if available.channels != CaptureChannels::Unavailable => MONO,
      _ => return false,
   };
   if sample_rate && !available.sample_rate {
      return false;
   }
   let rate = if sample_rate { RATE_48_KHZ } else { 0 };
   OPTIONS.store(channels | rate | kbps, Ordering::Relaxed);
   true
}

pub fn reset() {
   OPTIONS.store(0, Ordering::Relaxed);
   set_high_pass(false);
   set_microphone_gain(0);
}

pub fn high_pass_available() -> bool {
   FILTER_READY.load(Ordering::Relaxed)
}

pub fn set_high_pass(bypass: bool) {
   BYPASS_FILTER.store(bypass && high_pass_available(), Ordering::Relaxed);
}

pub fn microphone_gain_available() -> bool {
   high_pass_available() && INPUT_GAIN.get().is_some()
}

pub fn set_microphone_gain(gain: u32) {
   if gain <= 10 && (gain == 0 || microphone_gain_available()) {
      MICROPHONE_GAIN.store(gain, Ordering::Relaxed);
   }
}

fn bypass_filter() -> bool {
   BYPASS_FILTER.load(Ordering::Relaxed) || MICROPHONE_GAIN.load(Ordering::Relaxed) != 0
}

pub fn install(image: &Image<'static>) {
   let hook = |entry, prologue: phoenix_sigs::desktop::Prologue, detour| {
      // SAFETY: install runs before Discord starts. Each target's locator
      // checks its entry and each detour forwards the native Win64 arguments.
      unsafe { image.hook_verified_entry(entry, prologue.pattern, prologue.len, detour) }
         .map_err(|err| err.to_string())
   };
   if let Err(err) = install_bitrate(image) {
      log::warn!("voice bitrate: {err}");
   }
   if let Err(err) = install_high_pass(image) {
      log::warn!("microphone high-pass filter: {err}");
   }
   if high_pass_available()
      && let Err(err) = install_microphone_gain(image)
   {
      log::warn!("microphone gain: {err}");
   }
   match sigs::codecs(image).and_then(|found| {
      hook(
         found.entry,
         sigs::CODECS_ENTRY,
         set_codecs as *const () as usize,
      )
      .map(|trampoline| (trampoline, found.stereo))
   }) {
      Ok((trampoline, stereo)) => {
         // SAFETY: this is the trampoline for the voice codec configuration
         // setter.
         let _ = CODECS.set((
            unsafe { std::mem::transmute::<usize, SetCodecs>(trampoline) },
            stereo,
         ));
      },
      Err(err) => log::warn!("voice stereo: {err}"),
   }
   match sigs::capture(image).and_then(|found| {
      hook(
         found.entry,
         sigs::CAPTURE_ENTRY,
         capture_config as *const () as usize,
      )
      .map(|trampoline| (trampoline, found))
   }) {
      Ok((trampoline, found)) => {
         // SAFETY: this is the trampoline for the capture configuration copier.
         let _ = CAPTURE.set((
            unsafe { std::mem::transmute::<usize, CaptureConfig>(trampoline) },
            found,
         ));
      },
      Err(err) => log::warn!("voice capture: {err}"),
   }
   match sigs::mono_downmix(image).and_then(|found| {
      hook(
         found.entry,
         sigs::MONO_DOWNMIX_ENTRY,
         init_capture_format as *const () as usize,
      )
      .map(|trampoline| (trampoline, found.multichannel))
   }) {
      Ok((trampoline, multichannel)) => {
         // SAFETY: the locator verifies the native capture initializer entry.
         let original = unsafe { std::mem::transmute::<usize, InitCaptureFormat>(trampoline) };
         let _ = CAPTURE_FORMAT.set((original, multichannel));
      },
      Err(err) => log::warn!("microphone mono downmix: {err}"),
   }
   let controls = controls();
   log::info!(
      "voice quality: bitrate={}, channels={:?}, sample rate={}",
      controls.bitrate,
      controls.channels,
      controls.sample_rate
   );
}

fn install_high_pass(image: &Image<'static>) -> Result<(), String> {
   let found = sigs::high_pass(image)?;
   // SAFETY: the targets and original argument layouts were verified by the
   // locator and the hooks are installed before capture can run.
   unsafe {
      for (address, entry, detour, slot) in [
         (
            found.node,
            sigs::FILTER_NODE_ENTRY,
            filter_node as *const () as usize,
            &FILTER_NODE,
         ),
         (
            found.capture,
            sigs::FILTER_CAPTURE_ENTRY,
            filter_capture as *const () as usize,
            &FILTER_CAPTURE,
         ),
      ] {
         let original = image
            .hook_verified_entry(address, entry.pattern, entry.len, detour)
            .map_err(|err| err.to_string())?;
         let _ = slot.set(std::mem::transmute::<usize, ProcessFilter>(original));
      }
      let _ = FILTER_MONO.set(std::mem::transmute::<usize, FilterMono>(found.mono));
      redirect_call(
         image,
         found.apm_call,
         found.mono,
         filter_apm as *const () as usize,
      )
      .map_err(|err| err.to_string())?;
   }
   FILTER_READY.store(true, Ordering::Relaxed);
   log::info!("microphone high-pass filter: installed native capture hooks");
   Ok(())
}

fn install_microphone_gain(image: &Image<'static>) -> Result<(), String> {
   let found = sigs::microphone_gain(image)?;
   // SAFETY: the locator verifies the Win64 call that processes converted
   // input PCM. Patches are installed before capture starts.
   unsafe {
      let original = std::mem::transmute::<usize, ProcessMicrophone>(found.process);
      redirect_call(
         image,
         found.site,
         found.process,
         amplify_microphone as *const () as usize,
      )
      .map_err(|err| err.to_string())?;
      let _ = INPUT_GAIN.set((original, found));
   }
   log::info!("microphone gain: installed capture PCM hook");
   Ok(())
}

extern "C" fn filter_node(filter: *mut u8, audio: *mut u8) {
   if !bypass_filter() {
      // SAFETY: the detour forwards both arguments to the original node.
      unsafe { FILTER_NODE.wait()(filter, audio) };
   }
}

extern "C" fn filter_capture(filter: *mut u8, audio: *mut u8) {
   if !bypass_filter() {
      // SAFETY: the detour forwards both arguments to the original capture
      // filter.
      unsafe { FILTER_CAPTURE.wait()(filter, audio) };
   }
}

extern "C" fn filter_apm(filter: *mut u8, samples: *mut f32, len: usize) {
   if !bypass_filter() {
      // SAFETY: the verified call site passes a live filter and an exclusive
      // PCM buffer.
      unsafe { FILTER_MONO.wait()(filter, samples, len) };
   }
}

extern "C" fn amplify_microphone(
   output: *mut u8,
   state: *mut u8,
   audio: *mut u8,
   context: *const u8,
) -> *mut u8 {
   let (original, fields) = INPUT_GAIN.wait();
   // SAFETY: conversion prepared this exclusive planar PCM block for the
   // capture graph. The locator verifies the native channel accessor.
   unsafe {
      if let Ok(gain @ 1..=10) = u8::try_from(MICROPHONE_GAIN.load(Ordering::Relaxed)) {
         apply_microphone_gain(audio, fields, gain);
      }
      original(output, state, audio, context)
   }
}

unsafe fn apply_microphone_gain(audio: *mut u8, fields: &sigs::MicrophoneGain, gain: u8) {
   // SAFETY: the caller owns the block and its layout has been verified.
   unsafe {
      let channels = audio.add(fields.channels).cast::<usize>().read_unaligned();
      let rate = audio.add(fields.rate).read();
      let (Ok(channels @ 1..=8), 0..=2) = (u8::try_from(channels), rate) else {
         return;
      };
      let count = 160 * (usize::from(rate) + 1) * usize::from(channels);
      let len = audio.add(fields.len).cast::<usize>().read_unaligned();
      let pcm = audio
         .add(fields.samples)
         .cast::<*mut f32>()
         .read_unaligned();
      if count > len || pcm.is_null() || !pcm.is_aligned() {
         return;
      }
      let scale = if gain <= 2 {
         f32::from(gain) / f32::from(channels).sqrt()
      } else {
         f32::from(channels + gain - 2)
      };
      for sample in std::slice::from_raw_parts_mut(pcm, count) {
         *sample *= scale;
      }
   }
}

extern "C" fn init_capture_format(
   output: *mut u8,
   state: *mut u8,
   channels: usize,
   rate: u32,
) -> *mut u8 {
   let &(original, multichannel) = CAPTURE_FORMAT.wait();
   // SAFETY: the state is exclusive during initialization. The located flag
   // selects channel-preserving setup with the device's existing buffers.
   unsafe {
      if channels == 2 && OPTIONS.load(Ordering::Relaxed) & STEREO != 0 {
         let flag = state.add(multichannel);
         let saved = flag.read();
         flag.write(1);
         let result = original(output, state, channels, rate);
         flag.write(saved);
         result
      } else {
         original(output, state, channels, rate)
      }
   }
}

fn install_bitrate(image: &Image<'static>) -> Result<(), String> {
   let found = sigs::bitrate(image)?;
   // SAFETY: the locator verifies the host targets, and Discord's main
   // thread hasn't started yet.
   unsafe {
      let entry = sigs::BITRATE_ENTRY;
      let trampoline = image
         .hook_verified_entry(
            found.entry,
            entry.pattern,
            entry.len,
            set_bitrate as *const () as usize,
         )
         .map_err(|err| err.to_string())?;
      let _ = BITRATE.set(std::mem::transmute::<usize, SetBitrate>(trampoline));
      let entry = sigs::OPUS_INIT_ENTRY;
      let trampoline = image
         .hook_verified_entry(
            found.opus_init,
            entry.pattern,
            entry.len,
            init_opus as *const () as usize,
         )
         .map_err(|err| err.to_string())?;
      let _ = OPUS_INIT.set(std::mem::transmute::<usize, InitOpus>(trampoline));
      let original = std::mem::transmute::<usize, SetOpusBitrate>(found.opus_setter);
      image
         .swap_words(&[(found.opus_slot, set_opus_bitrate as *const () as usize)])
         .map_err(|err| err.to_string())?;
      let _ = OPUS_BITRATE.set(original);
   }
   Ok(())
}

extern "C" fn set_bitrate(result: *mut u8, state: *mut u8, requested: i32) -> *mut u8 {
   let kbps = (OPTIONS.load(Ordering::Relaxed) & 0xFFFF) as u16;
   let target = if kbps == 0 || requested <= 0 {
      requested
   } else {
      i32::from(kbps) * 1000
   };
   // SAFETY: these are the caller's original arguments with a substituted
   // bitrate.
   unsafe { BITRATE.wait()(result, state, target) }
}

extern "C" fn set_opus_bitrate(encoder: *mut u8, requested: u32) {
   let kbps = OPTIONS.load(Ordering::Relaxed) & 0xFFFF;
   let target = if kbps == 0 || requested == 0 {
      requested
   } else {
      kbps * 1000
   };
   // SAFETY: preserve the encoder object and use its native validation and
   // limits.
   unsafe { OPUS_BITRATE.wait()(encoder, target) };
}

extern "C" fn init_opus(output: *mut u8, format: u32, channels: u32, config: *const u8) -> *mut u8 {
   let kbps = OPTIONS.load(Ordering::Relaxed) & 0xFFFF;
   // SAFETY: Opus creation writes a tagged result. Tag zero at +0x3d means its
   // encoder is initialized and can take the same bitrate setter as the vtable.
   unsafe {
      let result = OPUS_INIT.wait()(output, format, channels, config);
      if kbps != 0
         && output.add(0x3D).read() == 0
         && let Some(original) = OPUS_BITRATE.get()
      {
         original(output, kbps * 1000);
      }
      result
   }
}

extern "C" fn set_codecs(
   state: *mut u8,
   codecs: *mut u8,
   extra: *mut u8,
   seconds: u64,
   nanos: u32,
) {
   let &(original, stereo_offset) = CODECS.wait();
   let options = OPTIONS.load(Ordering::Relaxed);
   // SAFETY: Phoenix passes a caller-owned codec config. The located function
   // reads this flag and copies it into its own state during the call.
   unsafe {
      if options & (MONO | STEREO) != 0 {
         let stereo = codecs.add(stereo_offset);
         let saved = stereo.read();
         stereo.write(u8::from(options & STEREO != 0));
         original(state, codecs, extra, seconds, nanos);
         stereo.write(saved);
      } else {
         original(state, codecs, extra, seconds, nanos);
      }
   }
}

extern "C" fn capture_config(output: *mut u8, state: *const u8) -> *mut u8 {
   let (original, found) = CAPTURE.wait();
   let options = OPTIONS.load(Ordering::Relaxed);
   // SAFETY: the original initializes the tag and, for the populated variant,
   // the capture config. Its two u32 field offsets are verified by the locator.
   unsafe {
      let result = original(output, state);
      if options & (RATE_48_KHZ | MONO | STEREO) != 0 && output.cast::<u32>().read_unaligned() <= 1
      {
         if options & RATE_48_KHZ != 0 {
            output
               .add(found.sample_rate)
               .cast::<u32>()
               .write_unaligned(48_000);
         }
         if options & (MONO | STEREO) != 0 {
            let channels = if options & STEREO != 0 { 2 } else { 1 };
            output
               .add(found.channels)
               .cast::<u32>()
               .write_unaligned(channels);
         }
      }
      result
   }
}
