//! Screen-share rates, frames and pacing in the engine's process.

use std::{
   cell::Cell,
   ptr::null_mut,
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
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

type Configure = unsafe extern "C" fn(*mut u8, u64, u32);
type Limits = unsafe extern "C" fn(*mut [i64; 3], *mut u8) -> *mut [i64; 3];
type Tick = unsafe extern "C" fn(*mut u8, u64, u32, usize, usize);
/// The encoder's commands: a tag with its value after it.
type Command = unsafe extern "C" fn(*mut u8, *mut u64, u64, u32);
type Leak = unsafe extern "C" fn(*mut u8, u32);
type UpdatePacer = unsafe extern "C" fn(*mut u8, i64);

const VIDEO_OPTIONS: u64 = 0x8000_0000_0000_0002;
const KEYFRAME_INTERVAL: u64 = 0x8000_0000_0000_0004;
/// Longer than any command, which the engine copies whole.
const COMMAND_WORDS: usize = 32;

struct Sender {
   at:         sigs::Sender,
   configure:  Configure,
   limits:     Limits,
   tick:       Tick,
   command:    Command,
   local_rate: Command,
   rate:       Command,
}

static SENDER: OnceLock<Sender> = OnceLock::new();
/// The keyframe interval Discord last set, with its sender.
static KEYFRAME: Mutex<Option<(usize, u32)>> = Mutex::new(None);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Video {
   fps:   i32,
   rates: [i32; 3],
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Wanted {
   video:          Option<Video>,
   encoder_target: u32,
   encoder_cap:    u32,
   keyframe_ms:    u32,
}

thread_local! {
   /// The screen share this thread is ticking.
   static TICKING: Cell<*mut u8> = const { Cell::new(null_mut()) };
   /// What the last screen share ticked here runs with, and its encoder.
   static APPLIED: Cell<([usize; 2], Wanted)> = const {
      Cell::new(([0; 2], Wanted {
         video:          None,
         encoder_target: 0,
         encoder_cap:    0,
         keyframe_ms:    0,
      }))
   };
}

/// The custom quality, once its three rates are in order. The page changes one
/// number at a time.
fn video() -> Option<Video> {
   let settings = settings();
   let rate = |value| i32::try_from(load(value)).ok().filter(|rate| (1..=20_000_000).contains(rate));
   let rates = [
      rate(&settings.video_minimum)?,
      rate(&settings.video_target)?,
      rate(&settings.video_maximum)?,
   ];
   rates.is_sorted().then(|| {
      Video {
         fps: i32::try_from(load(&settings.video_fps).min(120)).unwrap_or(0),
         rates,
      }
   })
}

fn wanted() -> Wanted {
   let settings = settings();
   Wanted {
      video:          video(),
      encoder_target: load(&settings.encoder_target).min(20_000_000),
      encoder_cap:    load(&settings.encoder_cap).min(20_000_000),
      keyframe_ms:    load(&settings.keyframe_ms).min(30_000),
   }
}

impl Sender {
   /// # Safety
   ///
   /// `state` is a live sender.
   const unsafe fn is_screen(&self, state: *const u8) -> bool {
      // SAFETY: the locator read both flags' offsets.
      unsafe { state.add(self.at.active).read() == 1 && state.add(self.at.screen).read() == 1 }
   }

   /// The address of the state's encoder: a box on this thread, or what it
   /// shares with its own thread.
   ///
   /// # Safety
   ///
   /// `state` is a live sender.
   const unsafe fn encoder_id(&self, state: *const u8) -> usize {
      const LOCAL: usize = usize::MAX - 1;
      // SAFETY: `COMMAND` in the locator reads the same tag, and each kind's
      // command function its pointer.
      unsafe {
         let encoder = state.add(self.at.encoder);
         let word = if encoder.cast::<usize>().read_unaligned() == LOCAL { 1 } else { 10 };
         encoder
            .add(word * size_of::<usize>())
            .cast::<usize>()
            .read_unaligned()
      }
   }

   /// The frame rate with the three bit rates after it.
   const fn quality(&self, state: *mut u8) -> *mut [i32; 4] {
      state.wrapping_add(self.at.fps).cast()
   }
}

const fn over(native: [i32; 4], video: Video) -> [i32; 4] {
   let [minimum, target, maximum] = video.rates;
   let fps = if video.fps == 0 { native[0] } else { video.fps };
   [fps, minimum, target, maximum]
}

pub fn install(image: &Image<'static>) -> Result<(), String> {
   let at = sigs::sender(image)?;
   // SAFETY: no engine thread runs yet. The locator checked each target, and
   // each detour takes and returns what its target does.
   unsafe {
      let sender = Sender {
         at,
         configure: hook(image, at.configure, configure as *const () as usize)?,
         limits: hook(image, at.limits, limits as *const () as usize)?,
         tick: hook_call(image, at.tick_call, tick as *const () as usize)?,
         command: hook_call(image, at.options_call, options as *const () as usize)?,
         local_rate: hook_call(image, at.rate_calls[0], local_rate as *const () as usize)?,
         rate: hook_call(image, at.rate_calls[1], remote_rate as *const () as usize)?,
      };
      let _ = SENDER.set(sender);
      hook_call::<Command>(image, at.keyframe_call, keyframe as *const () as usize)?;
   }
   Ok(())
}

unsafe extern "C" fn configure(state: *mut u8, seconds: u64, nanos: u32) {
   let sender = SENDER.wait();
   let quality = sender.quality(state);
   // SAFETY: Discord calls this on the sender's thread, which owns the state.
   // The rates go back before anything else reads them.
   unsafe {
      match video().filter(|_| sender.is_screen(state)) {
         Some(video) => {
            let native = quality.read_unaligned();
            quality.write_unaligned(over(native, video));
            (sender.configure)(state, seconds, nanos);
            quality.write_unaligned(native);
         },
         None => (sender.configure)(state, seconds, nanos),
      }
   }
}

unsafe extern "C" fn limits(out: *mut [i64; 3], state: *mut u8) -> *mut [i64; 3] {
   let sender = SENDER.wait();
   // SAFETY: as in `configure`, and the original fills all of `out`.
   unsafe {
      let Some(video) = video().filter(|_| sender.is_screen(state)) else {
         return (sender.limits)(out, state);
      };
      let quality = sender.quality(state);
      let native = quality.read_unaligned();
      quality.write_unaligned(over(native, video));
      let result = (sender.limits)(out, state);
      quality.write_unaligned(native);
      let [_, _, most] = out.read_unaligned();
      if most > 0 {
         let [minimum, target, maximum] = video.rates.map(i64::from);
         let most = most.min(maximum).max(minimum);
         out.write_unaligned([minimum, target.min(most), most]);
      }
      result
   }
}

unsafe extern "C" fn tick(state: *mut u8, seconds: u64, nanos: u32, context: usize, span: usize) {
   let sender = SENDER.wait();
   // SAFETY: as in `configure`. The original borrows the state only for the
   // call, so the quality can go back after it.
   unsafe {
      if !sender.is_screen(state) {
         return (sender.tick)(state, seconds, nanos, context, span);
      }
      let wanted = wanted();
      // A new encoder starts with Discord's own settings.
      let owner = [state as usize, sender.encoder_id(state)];
      let (known, applied) = APPLIED.get();
      let applied = if known == owner { applied } else { Wanted::default() };
      if applied != wanted {
         APPLIED.set((owner, wanted));
         refresh(sender, state, seconds, nanos, applied, wanted);
      }
      let quality = sender.quality(state);
      let native = quality.read_unaligned();
      if let Some(video) = wanted.video {
         quality.write_unaligned(over(native, video));
         note(Applied::ShareQuality);
      }
      let before = TICKING.replace(state);
      (sender.tick)(state, seconds, nanos, context, span);
      TICKING.set(before);
      if wanted.video.is_some() {
         quality.write_unaligned(native);
      }
   }
}

/// Tells the encoder what changed, since Discord only does when its own
/// settings change.
///
/// # Safety
///
/// `state` is a live screen share on its own thread.
unsafe fn refresh(
   sender: &Sender,
   state: *mut u8,
   seconds: u64,
   nanos: u32,
   applied: Wanted,
   wanted: Wanted,
) {
   // SAFETY: the state holds its encoder at this offset. Commands are plain
   // numbers in a buffer longer than the engine copies.
   unsafe {
      let encoder = state.add(sender.at.encoder);
      if applied.video != wanted.video {
         let mut command = [0_u64; COMMAND_WORDS];
         command[0] = VIDEO_OPTIONS;
         // The options are the frame size, then the quality.
         let size = sender.quality(state).byte_sub(8).cast::<[i32; 2]>();
         (&raw mut command[1]).cast::<[i32; 2]>().write(size.read_unaligned());
         let native = sender.quality(state).read_unaligned();
         (&raw mut command[2])
            .cast::<[i32; 4]>()
            .write(wanted.video.map_or(native, |video| over(native, video)));
         (sender.command)(encoder, command.as_mut_ptr(), seconds, nanos);
         configure(state, seconds, nanos);
      }
      if applied.keyframe_ms != wanted.keyframe_ms {
         let native = KEYFRAME
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .filter(|&(owner, _)| owner == state as usize)
            .map_or(0, |(_, native)| native);
         let mut command = [0_u64; COMMAND_WORDS];
         command[0] = KEYFRAME_INTERVAL;
         command[1] = u64::from(if wanted.keyframe_ms == 0 { native } else { wanted.keyframe_ms });
         (sender.command)(encoder, command.as_mut_ptr(), seconds, nanos);
         note(Applied::KeyframeInterval);
      }
      if (applied.encoder_target, applied.encoder_cap)
         != (wanted.encoder_target, wanted.encoder_cap)
      {
         // `None`, so this tick sends the rate again.
         state.add(sender.at.sent_rate).cast::<u32>().write_unaligned(0);
      }
   }
}

unsafe extern "C" fn options(encoder: *mut u8, command: *mut u64, seconds: u64, nanos: u32) {
   let sender = SENDER.wait();
   // SAFETY: this call passes the encoder inside a sender, and the command is
   // the caller's own copy of the six options.
   unsafe {
      if let Some(video) =
         video().filter(|_| sender.is_screen(encoder.sub(sender.at.encoder)))
      {
         let quality = command.add(2).cast::<[i32; 4]>();
         quality.write_unaligned(over(quality.read_unaligned(), video));
      }
      (sender.command)(encoder, command, seconds, nanos);
   }
}

unsafe extern "C" fn keyframe(encoder: *mut u8, command: *mut u64, seconds: u64, nanos: u32) {
   let sender = SENDER.wait();
   // SAFETY: as in `options`, with the interval in milliseconds.
   unsafe {
      let state = encoder.sub(sender.at.encoder);
      if sender.is_screen(state) {
         let interval = command.add(1).cast::<u32>();
         *KEYFRAME.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((state as usize, interval.read_unaligned()));
         let wanted = wanted().keyframe_ms;
         if wanted != 0 {
            interval.write_unaligned(wanted);
         }
      }
      (sender.command)(encoder, command, seconds, nanos);
   }
}

/// Swaps the bitrate in the tick's own command, `Some(rate)` as two `u32`.
///
/// # Safety
///
/// `command` is the tick's bitrate command.
unsafe fn set_rate(sender: &Sender, command: *mut u64) {
   let state = TICKING.get();
   let wanted = wanted();
   if state.is_null() || (wanted.encoder_target, wanted.encoder_cap) == (0, 0) {
      return;
   }
   // SAFETY: the tick runs on this thread with this live state.
   unsafe {
      let value = command.add(1).cast::<[u32; 2]>();
      let [some, automatic] = value.read_unaligned();
      let network = state.add(sender.at.network).cast::<i64>().read_unaligned();
      let Some(network) = u32::try_from(network).ok().filter(|&rate| rate > 0) else {
         return;
      };
      if some != 1 || automatic == 0 {
         return;
      }
      let most = if wanted.encoder_cap == 0 { network } else { network.min(wanted.encoder_cap) };
      let target = if wanted.encoder_target == 0 { automatic } else { wanted.encoder_target };
      value.write_unaligned([1, target.min(most)]);
      note(Applied::EncoderRate);
   }
}

unsafe extern "C" fn local_rate(encoder: *mut u8, command: *mut u64, seconds: u64, nanos: u32) {
   let sender = SENDER.wait();
   // SAFETY: forwards the tick's command.
   unsafe {
      set_rate(sender, command);
      (sender.local_rate)(encoder, command, seconds, nanos);
   }
}

unsafe extern "C" fn remote_rate(encoder: *mut u8, command: *mut u64, seconds: u64, nanos: u32) {
   let sender = SENDER.wait();
   // SAFETY: forwards the tick's command.
   unsafe {
      set_rate(sender, command);
      (sender.rate)(encoder, command, seconds, nanos);
   }
}

static LEAK: OnceLock<(Leak, usize)> = OnceLock::new();

pub fn install_frame_drop(image: &Image<'static>) -> Result<(), String> {
   let at = sigs::frame_drop(image)?;
   // SAFETY: no engine thread runs yet, and the detour takes the dropper and
   // frame rate the call passes.
   let original = unsafe { hook_call(image, at.call, leak as *const () as usize)? };
   let _ = LEAK.set((original, at.enabled));
   Ok(())
}

unsafe extern "C" fn leak(dropper: *mut u8, fps: u32) {
   let &(original, enabled) = LEAK.wait();
   // SAFETY: the encoder owns the dropper, sets its switch again for the next
   // frame, and reads it right after this call.
   unsafe {
      original(dropper, fps);
      if load(&settings().keep_frames) != 0 {
         dropper.add(enabled).write(0);
         note(Applied::KeptFrames);
      }
   }
}

static UPDATE_PACER: OnceLock<(UpdatePacer, sigs::Pacer)> = OnceLock::new();

pub fn install_pacer(image: &Image<'static>) -> Result<(), String> {
   let at = sigs::pacer(image)?;
   // SAFETY: no engine thread runs yet, and the detour takes the pacer and
   // time the update does.
   let original = unsafe { hook(image, at.update, update_pacer as *const () as usize)? };
   let _ = UPDATE_PACER.set((original, at));
   Ok(())
}

unsafe extern "C" fn update_pacer(pacer: *mut u8, now: i64) {
   let (original, at) = UPDATE_PACER.wait();
   let mbps = load(&settings().pacer_mbps).min(20);
   // SAFETY: the update borrows the pacer exclusively and leaves both rates
   // set.
   unsafe {
      original(pacer, now);
      if mbps != 0 {
         let rate = pacer.add(at.rate).cast::<i64>().read_unaligned();
         let base = pacer.add(at.base).cast::<i64>().read_unaligned();
         // Keeps the raise the update makes for a long queue.
         if base > 0 && rate == base {
            pacer
               .add(at.rate)
               .cast::<i64>()
               .write_unaligned(i64::from(mbps) * 1_000_000);
            note(Applied::PacerRate);
         }
      }
   }
}

/// Runs the hooked pacer update on a pacer with nothing queued.
#[cfg(test)]
pub fn check_pacer(image: &Image<'static>) {
   let at = UPDATE_PACER.get().unwrap().1;
   let mut pacer = [0_i64; 256];
   let address = pacer.as_mut_ptr();
   let base = at.base / 8;
   let rate = at.rate / 8;
   // SAFETY: the update reads its rates and switches, then returns with its
   // queue handling off.
   let update = unsafe { std::mem::transmute::<usize, UpdatePacer>(at.update) };
   assert!(image.function_containing(at.update).is_some());
   pacer[base] = 5_000_000;
   // SAFETY: as above, on a pacer larger than the fields it reads.
   unsafe { update(address.cast(), 0) };
   assert_eq!(pacer[rate], 5_000_000);
   super::store(&settings().pacer_mbps, 20);
   // SAFETY: as above.
   unsafe { update(address.cast(), 0) };
   assert_eq!(pacer[rate], 20_000_000);
   super::store(&settings().pacer_mbps, 0);
}
