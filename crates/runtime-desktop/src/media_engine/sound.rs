//! Voice and shared audio in the engine's process.

use std::{
   cell::Cell,
   ffi::c_void,
   sync::{
      OnceLock,
      atomic::{
         AtomicUsize,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::media_engine as sigs;

use super::{
   Applied,
   hook,
   hook_call,
   load,
   note,
   settings,
};

type SetBitrate = unsafe extern "C" fn(*mut u8, u32);
type Encode = unsafe extern "C" fn(*mut u8, *mut u8, *const f32, usize, *mut u8, usize) -> *mut u8;
type Control = unsafe extern "C" fn(*mut c_void, i32, ...) -> i32;
type SharedTick = unsafe extern "C" fn(usize, usize, usize, usize) -> usize;
type Setup = unsafe extern "C" fn(*mut u8, *mut u8, usize, u32) -> *mut u8;
type Process = unsafe extern "C" fn(*mut u8, *mut u8, *mut u8, *mut u8) -> *mut u8;
type Filter = unsafe extern "C" fn(*mut u8, *mut u8);
type FilterChannel = unsafe extern "C" fn(*mut u8, *mut f32, usize);

const SET_BITRATE: i32 = 4002;
const GET_BITRATE: i32 = 4003;
const SET_FORCE_CHANNELS: i32 = 4022;
const GET_FORCE_CHANNELS: i32 = 4023;

struct Opus {
   at:          sigs::Opus,
   set_bitrate: SetBitrate,
   encode:      Encode,
   control:     Control,
   shared_tick: SharedTick,
}

/// The shared-audio encoder's own values and the ones it runs with.
#[derive(Clone, Copy)]
struct Shared {
   encoder: usize,
   native:  [i32; 2],
   applied: [i32; 2],
}

static OPUS: OnceLock<Opus> = OnceLock::new();
/// The encoder shared audio last went through.
static SHARED_ENCODER: AtomicUsize = AtomicUsize::new(0);

thread_local! {
   static SHARING: Cell<bool> = const { Cell::new(false) };
   static SHARED: Cell<Option<Shared>> = const { Cell::new(None) };
}

pub fn install_opus(image: &Image<'static>) -> Result<(), String> {
   let at = sigs::opus(image)?;
   let read = |slot| image.read_usize(slot).ok_or("missing Opus method");
   let (set_bitrate, encode) = (read(at.bitrate_slot)?, read(at.encode_slot)?);
   // SAFETY: no engine thread runs yet. The locator checked both methods and
   // libopus' control function, and each detour has its target's ABI.
   unsafe {
      let shared_tick = hook_call(image, at.shared_call, share as *const () as usize)?;
      let _ = OPUS.set(Opus {
         at,
         set_bitrate: std::mem::transmute::<usize, SetBitrate>(set_bitrate),
         encode: std::mem::transmute::<usize, Encode>(encode),
         control: std::mem::transmute::<usize, Control>(at.control),
         shared_tick,
      });
      image
         .swap_words(&[
            (at.bitrate_slot, voice_bitrate as *const () as usize),
            (at.encode_slot, encode_sound as *const () as usize),
         ])
         .map_err(|err| err.to_string())?;
   }
   Ok(())
}

unsafe extern "C" fn share(a: usize, b: usize, c: usize, d: usize) -> usize {
   let before = SHARING.replace(true);
   // SAFETY: forwards the call's four arguments.
   let result = unsafe { (OPUS.wait().shared_tick)(a, b, c, d) };
   SHARING.set(before);
   result
}

unsafe extern "C" fn voice_bitrate(encoder: *mut u8, requested: u32) {
   let opus = OPUS.wait();
   let shared = SHARING.get() || SHARED_ENCODER.load(Ordering::Relaxed) == encoder as usize;
   let kbps = load(&settings().voice_kbps).min(510);
   if shared {
      // The encoder now runs with Discord's own rate, which the next packet
      // changes again.
      if let Some(mut own) = SHARED.get().filter(|own| own.encoder == encoder as usize) {
         own.native[0] = i32::try_from(requested).unwrap_or(own.native[0]);
         own.applied[0] = own.native[0];
         SHARED.set(Some(own));
      }
   }
   let rate = if shared || kbps == 0 || requested == 0 {
      requested
   } else {
      note(Applied::VoiceRate);
      kbps * 1000
   };
   // SAFETY: forwards the encoder to its own method.
   unsafe { (opus.set_bitrate)(encoder, rate) };
}

unsafe extern "C" fn encode_sound(
   out: *mut u8,
   encoder: *mut u8,
   pcm: *const f32,
   samples: usize,
   packet: *mut u8,
   capacity: usize,
) -> *mut u8 {
   let opus = OPUS.wait();
   // SAFETY: forwards the method's arguments, with an encoder this thread owns
   // for the call.
   unsafe {
      if SHARING.get() {
         SHARED_ENCODER.store(encoder as usize, Ordering::Relaxed);
         tune_shared(opus, encoder);
      }
      (opus.encode)(out, encoder, pcm, samples, packet, capacity)
   }
}

/// Gives the shared-audio encoder the chosen rate and channels, or its own
/// back.
///
/// # Safety
///
/// `encoder` is a live Opus encoder this thread owns.
unsafe fn tune_shared(opus: &Opus, encoder: *mut u8) {
   // SAFETY: the locator read both offsets from the encoder's methods.
   let (state, inputs) = unsafe {
      (
         encoder
            .add(opus.at.state)
            .cast::<*mut c_void>()
            .read_unaligned(),
         encoder.add(opus.at.channels).cast::<u16>().read_unaligned(),
      )
   };
   if state.is_null() || !matches!(inputs, 1 | 2) {
      return;
   }
   let settings = settings();
   let kbps = i32::try_from(load(&settings.shared_kbps).min(510)).unwrap_or(0);
   let channels = i32::try_from(load(&settings.shared_channels))
      .ok()
      .filter(|&channels| channels > 0 && channels <= i32::from(inputs));
   let get = |request| {
      let mut value = 0_i32;
      // SAFETY: both requests write one `i32`.
      let result = unsafe { (opus.control)(state, request, &raw mut value) };
      (result == 0).then_some(value)
   };
   let mut own = match SHARED.get().filter(|own| own.encoder == encoder as usize) {
      Some(own) => own,
      None if kbps == 0 && channels.is_none() => return,
      None => {
         let (Some(rate), Some(forced)) = (get(GET_BITRATE), get(GET_FORCE_CHANNELS)) else {
            return;
         };
         Shared {
            encoder: encoder as usize,
            native:  [rate, forced],
            applied: [rate, forced],
         }
      },
   };
   let wanted = [
      if kbps == 0 { own.native[0] } else { kbps * 1000 },
      channels.unwrap_or(own.native[1]),
   ];
   for (index, request) in [SET_BITRATE, SET_FORCE_CHANNELS].into_iter().enumerate() {
      if own.applied[index] != wanted[index] {
         // SAFETY: both requests take one `i32`.
         unsafe { (opus.control)(state, request, wanted[index]) };
         own.applied[index] = wanted[index];
         note(Applied::SharedAudio);
      }
   }
   SHARED.set(Some(own));
}

static SETUP: OnceLock<(Setup, usize)> = OnceLock::new();

pub fn install_downmix(image: &Image<'static>) -> Result<(), String> {
   let at = sigs::downmix(image)?;
   // SAFETY: no engine thread runs yet, and the detour has the setup's ABI.
   let original = unsafe { hook(image, at.setup, set_up_capture as *const () as usize)? };
   let _ = SETUP.set((original, at.multichannel));
   Ok(())
}

unsafe extern "C" fn set_up_capture(
   out: *mut u8,
   state: *mut u8,
   channels: usize,
   rate: u32,
) -> *mut u8 {
   let &(original, multichannel) = SETUP.wait();
   // SAFETY: the setup borrows the state exclusively, and reads this flag to
   // decide whether two channels become one.
   unsafe {
      if channels != 2 || load(&settings().voice_stereo) == 0 {
         return original(out, state, channels, rate);
      }
      let flag = state.add(multichannel);
      let native = flag.replace(1);
      let result = original(out, state, channels, rate);
      flag.write(native);
      note(Applied::StereoMicrophone);
      result
   }
}

struct Microphone {
   at:      sigs::Microphone,
   process: Process,
   node:    Filter,
   capture: Filter,
   channel: FilterChannel,
}

static MICROPHONE: OnceLock<Microphone> = OnceLock::new();

pub fn install_microphone(image: &Image<'static>) -> Result<(), String> {
   let at = sigs::microphone(image)?;
   // SAFETY: no engine thread runs yet, and each detour has its target's ABI.
   unsafe {
      let _ = MICROPHONE.set(Microphone {
         at,
         process: hook_call(image, at.process_call, process as *const () as usize)?,
         node: hook(image, at.node, filter_node as *const () as usize)?,
         capture: hook(image, at.capture, filter_capture as *const () as usize)?,
         channel: hook_call(image, at.channel_call, filter_channel as *const () as usize)?,
      });
   }
   Ok(())
}

fn skips_filter() -> bool {
   let skips = load(&settings().skip_high_pass) != 0 || load(&settings().microphone_gain) != 0;
   if skips {
      note(Applied::HighPassSkipped);
   }
   skips
}

unsafe extern "C" fn filter_node(filter: *mut u8, audio: *mut u8) {
   if !skips_filter() {
      // SAFETY: forwards the filter's arguments.
      unsafe { (MICROPHONE.wait().node)(filter, audio) };
   }
}

unsafe extern "C" fn filter_capture(filter: *mut u8, audio: *mut u8) {
   if !skips_filter() {
      // SAFETY: forwards the filter's arguments.
      unsafe { (MICROPHONE.wait().capture)(filter, audio) };
   }
}

unsafe extern "C" fn filter_channel(filter: *mut u8, samples: *mut f32, count: usize) {
   if !skips_filter() {
      // SAFETY: forwards the filter's arguments.
      unsafe { (MICROPHONE.wait().channel)(filter, samples, count) };
   }
}

unsafe extern "C" fn process(
   out: *mut u8,
   state: *mut u8,
   audio: *mut u8,
   context: *mut u8,
) -> *mut u8 {
   let microphone = MICROPHONE.wait();
   // SAFETY: the capture thread owns the audio block for this call.
   unsafe {
      if let Ok(gain @ 1..=10) = u8::try_from(load(&settings().microphone_gain)) {
         amplify(&microphone.at, audio, gain);
         note(Applied::MicrophoneGain);
      }
      (microphone.process)(out, state, audio, context)
   }
}

/// # Safety
///
/// `audio` is a live audio block no other thread reads.
unsafe fn amplify(at: &sigs::Microphone, audio: *mut u8, gain: u8) {
   // SAFETY: the locator read each offset, and the samples are checked against
   // the block's own count.
   unsafe {
      let word = |offset| audio.add(offset).cast::<usize>().read_unaligned();
      let rate = audio.add(at.rate).read();
      let (Ok(channels @ 1..=8), 0..=2) = (u8::try_from(word(at.channels)), rate) else {
         return;
      };
      let count = 160 * (usize::from(rate) + 1) * usize::from(channels);
      let samples = word(at.samples) as *mut f32;
      if count > word(at.len) || samples.is_null() || !samples.is_aligned() {
         return;
      }
      let scale = if gain <= 2 {
         f32::from(gain) / f32::from(channels).sqrt()
      } else {
         f32::from(channels + gain - 2)
      };
      for sample in std::slice::from_raw_parts_mut(samples, count) {
         *sample *= scale;
      }
   }
}

/// Runs the hooked capture filter on a block with no channels, then with the
/// filter skipped on a pointer it could not read.
#[cfg(test)]
pub fn check_filter(_: &Image<'static>) {
   let at = &MICROPHONE.get().unwrap().at;
   // SAFETY: the filter takes itself and an audio block.
   let filter = unsafe { std::mem::transmute::<usize, Filter>(at.capture) };
   let mut state = [0_u8; 64];
   let mut audio = [0_u8; 256];
   // SAFETY: both have no channels, so the filter reads only their headers.
   unsafe { filter(state.as_mut_ptr(), audio.as_mut_ptr()) };
   super::store(&settings().skip_high_pass, 1);
   // SAFETY: the skipped filter reads neither.
   unsafe { filter(std::ptr::null_mut(), std::ptr::null_mut()) };
   super::store(&settings().skip_high_pass, 0);

   let mut samples = [0.5_f32; 320];
   let mut block = [0_usize; 16];
   block[at.samples / 8] = samples.as_mut_ptr() as usize;
   block[at.len / 8] = samples.len();
   block[at.rate / 8] = 0;
   block[at.channels / 8] = 2;
   // SAFETY: the block describes `samples`.
   unsafe { amplify(at, block.as_mut_ptr().cast(), 3) };
   assert!(samples.iter().all(|&sample| (sample - 1.5).abs() < 1e-6));
}
