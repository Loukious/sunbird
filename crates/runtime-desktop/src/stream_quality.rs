//! Local stream-quality selection in Desktop Phoenix.

use std::{
   cell::Cell,
   mem::MaybeUninit,
   sync::{
      OnceLock,
      PoisonError,
      RwLock,
      atomic::{
         AtomicBool,
         AtomicU32,
         Ordering,
      },
   },
};

use phoenix_hook::{
   image::Image,
   x86::{
      hook_relative_entry,
      redirect_call,
   },
};
use phoenix_sigs::desktop_stream_quality;

type Check = unsafe extern "C" fn(*const u8, u8, u8, u8, u32, u32) -> bool;
type SerializeQuality = unsafe extern "C" fn(*mut u8, *const [i32; 7], *mut u8) -> *mut u8;
type ConfigureSender = unsafe extern "C" fn(*mut i32, u64, u32);
type SenderCap = unsafe extern "C" fn(*mut [i64; 3], *mut i32) -> *mut [i64; 3];
type VideoQualityOptions = [MaybeUninit<i32>; 6];
type SenderOptions = unsafe extern "C" fn(*mut i32, *const VideoQualityOptions, u64, u32);
type SenderTick = unsafe extern "C" fn(*mut i32, u64, u32, usize, usize);
type EncoderParams = unsafe extern "C" fn(*mut u32, *const u8) -> *mut u32;
type EncoderLimit = unsafe extern "C" fn(*mut i32) -> u64;
type DropFrame = unsafe extern "C" fn(*mut u8) -> bool;
type UpdatePacer = unsafe extern "C" fn(*mut i64, i64);
type PacerMediaRate = unsafe extern "C" fn(*const i64) -> i64;
type SetKeyframe = unsafe extern "C" fn(*mut i32, u32, u64, u32);

/// Explicit resolution/FPS, as opposed to a named stream preset.
const CUSTOM: u8 = 2;
/// The value of the predicate's first argument after the settings reference
/// when the stream is in a guild with a boost tier.
const GUILD_PRESENT: u8 = 1;

static CHECK: OnceLock<(Check, u8)> = OnceLock::new();
static UNLOCKED: AtomicBool = AtomicBool::new(false);
static VIDEO: OnceLock<(SerializeQuality, desktop_stream_quality::VideoQuality)> = OnceLock::new();
static SENDER: OnceLock<(ConfigureSender, desktop_stream_quality::SendQuality)> = OnceLock::new();
static SENDER_CAP: OnceLock<(SenderCap, desktop_stream_quality::SendQuality)> = OnceLock::new();
static SENDER_OPTIONS: OnceLock<(SenderOptions, desktop_stream_quality::SendQuality)> =
   OnceLock::new();
static SENDER_TICK: OnceLock<(SenderTick, desktop_stream_quality::SendQuality)> = OnceLock::new();
static SENDER_TICK_READY: AtomicBool = AtomicBool::new(false);
static ENCODER: OnceLock<(EncoderParams, usize)> = OnceLock::new();
static ENCODER_LIMIT: OnceLock<EncoderLimit> = OnceLock::new();
static ENCODER_READY: AtomicBool = AtomicBool::new(false);
static ENCODER_TARGET: AtomicU32 = AtomicU32::new(0);
static ENCODER_CAP: AtomicU32 = AtomicU32::new(0);
static OVERRIDE: RwLock<Option<VideoOverride>> = RwLock::new(None);
static FRAME_DROP: OnceLock<DropFrame> = OnceLock::new();
static FRAME_DROP_READY: AtomicBool = AtomicBool::new(false);
static BYPASS_FRAME_DROP: AtomicBool = AtomicBool::new(false);
static PACER: OnceLock<(UpdatePacer, usize, usize)> = OnceLock::new();
static PACER_MEDIA_RATE: OnceLock<PacerMediaRate> = OnceLock::new();
static PACER_MBPS: AtomicU32 = AtomicU32::new(0);
static KEYFRAME: OnceLock<(SetKeyframe, desktop_stream_quality::SendQuality)> = OnceLock::new();
static KEYFRAME_MS: AtomicU32 = AtomicU32::new(0);

thread_local! {
   static APPLIED_VIDEO: Cell<Option<(usize, VideoOverride)>> = const { Cell::new(None) };
   static ENCODER_STATE: Cell<*mut i32> = const { Cell::new(std::ptr::null_mut()) };
   static APPLIED_KEYFRAME: Cell<Option<KeyframeInterval>> = const { Cell::new(None) };
}

#[derive(Clone, Copy)]
struct KeyframeInterval {
   owner:   usize,
   native:  u32,
   applied: u32,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct VideoOverride {
   fps:     i32,
   minimum: i32,
   target:  i32,
   maximum: i32,
}

pub fn install(image: &Image<'static>) {
   if let Err(err) = install_video(image) {
      log::warn!("screen share options: {err}");
   }
   if let Err(err) = install_sender(image) {
      log::warn!("screen-share sender: {err}");
   }
   if let Err(err) = install_frame_drop(image) {
      log::warn!("frame-drop bypass: {err}");
   }
   if let Err(err) = install_pacer(image) {
      log::warn!("pacer drain: {err}");
   }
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
      image.hook_verified_entry(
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

fn install_video(image: &Image<'static>) -> Result<(), String> {
   let found = desktop_stream_quality::outgoing_video(image)?;
   let entry = desktop_stream_quality::VIDEO_QUALITY_ENTRY;
   // SAFETY: the serializer borrows a DesktopVideoQuality and is hooked at
   // startup.
   let original = unsafe {
      image.hook_verified_entry(
         found.serialize,
         entry.pattern,
         entry.len,
         serialize_video as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   // SAFETY: the trampoline takes the original Win64 arguments and return slot.
   let original = unsafe { std::mem::transmute::<usize, SerializeQuality>(original) };
   let _ = VIDEO.set((original, found));
   log::info!("screen share options: installed native quality hook");
   Ok(())
}

pub fn video_available() -> bool {
   SENDER_TICK_READY.load(Ordering::Acquire)
}

fn install_sender(image: &Image<'static>) -> Result<(), String> {
   let found = desktop_stream_quality::native_send(image)?;
   let attach = |addr, entry: phoenix_sigs::desktop::Prologue, detour| {
      // SAFETY: both functions are installed before the sender starts.
      unsafe { image.hook_verified_entry(addr, entry.pattern, entry.len, detour) }
         .map_err(|err| err.to_string())
   };
   let configure = attach(
      found.configure,
      desktop_stream_quality::SEND_QUALITY_ENTRY,
      configure_sender as *const () as usize,
   )?;
   // SAFETY: the verified trampolines use the original native arguments.
   let original = unsafe { std::mem::transmute::<usize, ConfigureSender>(configure) };
   let _ = SENDER.set((original, found));
   let cap_trampoline = attach(
      found.cap,
      desktop_stream_quality::SEND_CAP_ENTRY,
      sender_cap as *const () as usize,
   )?;
   // SAFETY: the cap calculation fills and returns its three-word output.
   let original_cap = unsafe { std::mem::transmute::<usize, SenderCap>(cap_trampoline) };
   let _ = SENDER_CAP.set((original_cap, found));
   let options_trampoline = attach(
      found.options,
      desktop_stream_quality::SEND_OPTIONS_ENTRY,
      update_sender_options as *const () as usize,
   )?;
   // SAFETY: the options command copies six words before it updates the sender.
   let options = unsafe { std::mem::transmute::<usize, SenderOptions>(options_trampoline) };
   let _ = SENDER_OPTIONS.set((options, found));
   // SAFETY: the call site passes the sender, its timestamp and both tick
   // context arguments.
   let tick = unsafe { std::mem::transmute::<usize, SenderTick>(found.tick) };
   let _ = SENDER_TICK.set((tick, found));
   // SAFETY: install runs before the media thread starts and preserves all five
   // arguments.
   unsafe {
      redirect_call(
         image,
         found.tick_call,
         found.tick,
         sender_tick as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   SENDER_TICK_READY.store(true, Ordering::Release);
   log::info!("screen-share sender: installed native bitrate and FPS hooks");
   if let Err(err) = install_encoder(image, found) {
      log::warn!("screen-share encoder: {err}");
   }
   if let Err(err) = install_keyframe(image, found) {
      log::warn!("screen-share keyframe interval: {err}");
   }
   Ok(())
}

fn install_keyframe(
   image: &Image<'static>,
   sender: desktop_stream_quality::SendQuality,
) -> Result<(), String> {
   let address = desktop_stream_quality::keyframe_interval(image, sender)?;
   let entry = desktop_stream_quality::KEYFRAME_ENTRY;
   // SAFETY: the sender and its native command handler are both located, and
   // the hook runs at startup.
   let trampoline = unsafe {
      image.hook_verified_entry(
         address,
         entry.pattern,
         entry.len,
         set_keyframe as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   // SAFETY: the command takes a sender, an interval in milliseconds and the
   // sender timestamp.
   let _ = KEYFRAME.set((
      unsafe { std::mem::transmute::<usize, SetKeyframe>(trampoline) },
      sender,
   ));
   log::info!("screen-share keyframe interval: installed native interval control");
   Ok(())
}

pub fn keyframe_available() -> bool {
   KEYFRAME.get().is_some()
}

pub fn set_keyframe_interval(interval_ms: u32) {
   if interval_ms == 0 || (500..=30_000).contains(&interval_ms) {
      KEYFRAME_MS.store(interval_ms, Ordering::Relaxed);
   }
}

extern "C" fn set_keyframe(state: *mut i32, native: u32, seconds: u64, nanos: u32) {
   let (original, fields) = KEYFRAME.wait();
   // SAFETY: the native settings caller passes the same sender type as the
   // tick.
   let applied = unsafe {
      if state.cast::<u8>().add(fields.screen).read() == 1 {
         let requested = KEYFRAME_MS.load(Ordering::Relaxed);
         let applied = if requested == 0 { native } else { requested };
         APPLIED_KEYFRAME.set(Some(KeyframeInterval {
            owner: state as usize,
            native,
            applied,
         }));
         applied
      } else {
         native
      }
   };
   // SAFETY: the interval is the only argument changed.
   unsafe { original(state, applied, seconds, nanos) };
}

fn refresh_keyframe(state: *mut i32, seconds: u64, nanos: u32) {
   let Some((original, _)) = KEYFRAME.get() else {
      return;
   };
   let requested = KEYFRAME_MS.load(Ordering::Relaxed);
   let mut interval = APPLIED_KEYFRAME
      .get()
      .filter(|entry| entry.owner == state as usize)
      .unwrap_or(KeyframeInterval {
         owner:   state as usize,
         native:  0,
         applied: 0,
      });
   let next = if requested == 0 {
      interval.native
   } else {
      requested
   };
   if next != interval.applied {
      interval.applied = next;
      APPLIED_KEYFRAME.set(Some(interval));
      // SAFETY: the sender tick supplies the verified native state and
      // timestamp.
      unsafe { original(state, next, seconds, nanos) };
   }
}

fn install_encoder(
   image: &Image<'static>,
   sender: desktop_stream_quality::SendQuality,
) -> Result<(), String> {
   let found = desktop_stream_quality::encoder_quality(image, sender)?;
   // SAFETY: the helper accepts the verified sender pointer and returns its
   // bitrate ceiling.
   let limit = unsafe { std::mem::transmute::<usize, EncoderLimit>(found.network_limit) };
   let _ = ENCODER_LIMIT.set(limit);
   // SAFETY: the encoder parameter builder has a verified prologue and output
   // layout.
   let trampoline = unsafe {
      hook_relative_entry(
         image,
         found.parameters,
         desktop_stream_quality::ENCODER_PARAMS_HEAD,
         encoder_parameters as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   // SAFETY: the builder takes the output slot and encoder state and returns
   // the output slot.
   let original = unsafe { std::mem::transmute::<usize, EncoderParams>(trampoline) };
   let _ = ENCODER.set((original, found.screen));
   // SAFETY: the tick passes the original sender pointer and expects a bitrate
   // in RAX.
   unsafe {
      redirect_call(
         image,
         found.network_call,
         found.network_limit,
         encoder_cap as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   ENCODER_READY.store(true, Ordering::Release);
   log::info!("screen-share encoder: installed target and network cap controls");
   Ok(())
}

fn video_override() -> Option<VideoOverride> {
   *OVERRIDE.read().unwrap_or_else(PoisonError::into_inner)
}

const unsafe fn is_screen_sender(
   state: *const u8,
   fields: &desktop_stream_quality::SendQuality,
) -> bool {
   // SAFETY: the caller passes a live sender, and the locator checks both
   // flags.
   unsafe { state.add(fields.active).read() == 1 && state.add(fields.screen).read() == 1 }
}

extern "C" fn configure_sender(state: *mut i32, seconds: u64, nanos: u32) {
   let (original, fields) = SENDER.wait();
   // SAFETY: Phoenix owns this state on the sender thread. The original reads
   // the three rate fields while building the bitrate constraints.
   unsafe {
      if let Some(settings) = video_override()
         && is_screen_sender(state.cast(), fields)
      {
         let rates = state.byte_add(fields.minimum).cast::<[i32; 3]>();
         let saved = rates.read_unaligned();
         let applied = [settings.minimum, settings.target, settings.maximum];
         rates.write_unaligned(applied);
         original(state, seconds, nanos);
         rates.write_unaligned(saved);
      } else {
         original(state, seconds, nanos);
      }
   }
}

extern "C" fn sender_cap(output: *mut [i64; 3], state: *mut i32) -> *mut [i64; 3] {
   let (original, fields) = SENDER_CAP.wait();
   // SAFETY: the native calculation fills three signed rate values in the
   // output.
   unsafe {
      if let Some(settings) = video_override()
         && is_screen_sender(state.cast(), fields)
      {
         let max = state.byte_add(fields.maximum);
         let saved = max.read_unaligned();
         max.write_unaligned(settings.maximum);
         let result = original(output, state);
         max.write_unaligned(saved);
         let [_, _, ceiling] = output.read_unaligned();
         if ceiling > 0 {
            let minimum = i64::from(settings.minimum);
            let ceiling = ceiling.clamp(minimum, i64::from(settings.maximum));
            output.write_unaligned([minimum, i64::from(settings.target).min(ceiling), ceiling]);
         }
         result
      } else {
         original(output, state)
      }
   }
}

extern "C" fn sender_tick(state: *mut i32, seconds: u64, nanos: u32, context: usize, span: usize) {
   let (original, fields) = SENDER_TICK.wait();
   // SAFETY: the tick runs on the sender thread and reads the verified quality
   // record. Its callers apply incoming quality updates before dispatching the
   // tick.
   unsafe {
      let key = state as usize;
      if !is_screen_sender(state.cast(), fields) {
         APPLIED_VIDEO.with(|applied| {
            if applied.get().is_some_and(|(owner, _)| owner == key) {
               applied.set(None);
            }
         });
         original(state, seconds, nanos, context, span);
         return;
      }
      refresh_keyframe(state, seconds, nanos);
      let settings = video_override();
      let refresh = APPLIED_VIDEO.with(|applied| {
         let next = settings.map(|settings| (key, settings));
         let previous = applied.get();
         if next.is_some() || previous.is_some_and(|(owner, _)| owner == key) {
            applied.set(next);
            previous != next
         } else {
            false
         }
      });
      let quality = state.byte_add(fields.fps).cast::<[i32; 4]>();
      if refresh {
         let base = quality
            .cast::<MaybeUninit<i32>>()
            .sub(2)
            .cast::<VideoQualityOptions>();
         let mut options = base.read_unaligned();
         if let Some(settings) = settings {
            apply_sender_options(&mut options, settings);
         }
         SENDER_OPTIONS.wait().0(state, &raw const options, seconds, nanos);
      }
      let Some(settings) = settings else {
         run_screen_tick(*original, state, seconds, nanos, context, span);
         return;
      };
      let saved = quality.read_unaligned();
      let fps = if settings.fps == 0 {
         saved[0]
      } else {
         settings.fps
      };
      quality.write_unaligned([fps, settings.minimum, settings.target, settings.maximum]);
      run_screen_tick(*original, state, seconds, nanos, context, span);
      quality.write_unaligned(saved);
      if refresh {
         log::info!(
            "screen-share sender: applied encoder and call bitrate [{}, {}, {}] bps at {fps} FPS",
            settings.minimum,
            settings.target,
            settings.maximum,
         );
      }
   }
}

unsafe fn run_screen_tick(
   original: SenderTick,
   state: *mut i32,
   seconds: u64,
   nanos: u32,
   context: usize,
   span: usize,
) {
   // SAFETY: the original tick runs synchronously on the sender thread.
   unsafe {
      ENCODER_STATE.with(|current| {
         let previous = current.replace(state);
         original(state, seconds, nanos, context, span);
         current.set(previous);
      });
   }
}

extern "C" fn encoder_parameters(output: *mut u32, state: *const u8) -> *mut u32 {
   let &(original, screen) = ENCODER.wait();
   let target = ENCODER_TARGET.load(Ordering::Relaxed);
   let cap = ENCODER_CAP.load(Ordering::Relaxed);
   // SAFETY: the locator verifies the screen flag and the initialized target
   // and maximum fields in the parameter record.
   unsafe {
      let result = original(output, state);
      if (target != 0 || cap != 0) && state.add(screen).read() == 1 {
         let rates = output.add(5).cast::<[u32; 2]>();
         let [automatic, maximum] = rates.read_unaligned();
         if automatic > 0 && maximum > 0 {
            let maximum = if cap == 0 { maximum } else { maximum.min(cap) };
            let requested = if target == 0 { automatic } else { target };
            rates.write_unaligned([requested.min(maximum), maximum]);
         }
      }
      result
   }
}

extern "C" fn encoder_cap(state: *mut i32) -> u64 {
   // SAFETY: the native tick passes its sender pointer.
   let limit = unsafe { ENCODER_LIMIT.wait()(state) };
   let cap = ENCODER_CAP.load(Ordering::Relaxed);
   if cap != 0 && ENCODER_READY.load(Ordering::Acquire) && ENCODER_STATE.with(Cell::get) == state {
      limit.min(u64::from(cap))
   } else {
      limit
   }
}

pub fn encoder_available() -> bool {
   ENCODER_READY.load(Ordering::Acquire)
}

pub fn configure_encoder(target_kbps: u32, cap_kbps: u32) {
   if target_kbps <= 20_000 && cap_kbps <= 20_000 {
      ENCODER_TARGET.store(target_kbps * 1000, Ordering::Relaxed);
      ENCODER_CAP.store(cap_kbps * 1000, Ordering::Relaxed);
   }
}

const fn apply_sender_options(quality: &mut VideoQualityOptions, settings: VideoOverride) {
   if settings.fps != 0 {
      quality[2].write(settings.fps);
   }
   quality[3].write(settings.minimum);
   quality[4].write(settings.target);
   quality[5].write(settings.maximum);
}

extern "C" fn update_sender_options(
   state: *mut i32,
   quality: *const VideoQualityOptions,
   seconds: u64,
   nanos: u32,
) {
   let (original, fields) = SENDER_OPTIONS.wait();
   // SAFETY: the host borrows the options for this call. Keep its local copy
   // intact so the next tick can restore the native values when disabled.
   unsafe {
      if let Some(settings) = video_override()
         && is_screen_sender(state.cast(), fields)
      {
         let native = quality.read_unaligned();
         let mut options = native;
         apply_sender_options(&mut options, settings);
         original(state, &raw const options, seconds, nanos);
         state
            .byte_add(fields.fps)
            .cast::<[MaybeUninit<i32>; 4]>()
            .write_unaligned([native[2], native[3], native[4], native[5]]);
      } else {
         original(state, quality, seconds, nanos);
      }
   }
}

pub fn configure_video(enabled: bool, minimum: i32, target: i32, maximum: i32, fps: i32) -> bool {
   if !enabled {
      reset_video();
      return true;
   }
   if !video_available()
      || !(100..=20_000).contains(&minimum)
      || minimum > target
      || target > maximum
      || maximum > 20_000
      || !(0..=120).contains(&fps)
   {
      return false;
   }
   *OVERRIDE.write().unwrap_or_else(PoisonError::into_inner) = Some(VideoOverride {
      fps,
      minimum: minimum * 1000,
      target: target * 1000,
      maximum: maximum * 1000,
   });
   true
}

pub fn reset_video() {
   *OVERRIDE.write().unwrap_or_else(PoisonError::into_inner) = None;
}

fn install_frame_drop(image: &Image<'static>) -> Result<(), String> {
   let found = desktop_stream_quality::frame_drop(image)?;
   // SAFETY: the verified encoder call uses this one-argument Win64 predicate.
   let original = unsafe { std::mem::transmute::<usize, DropFrame>(found.predicate) };
   let _ = FRAME_DROP.set(original);
   // SAFETY: install runs before Discord starts, and the detour keeps the
   // call's ABI.
   unsafe {
      redirect_call(
         image,
         found.call,
         found.predicate,
         drop_frame as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   FRAME_DROP_READY.store(true, Ordering::Relaxed);
   log::info!("frame-drop bypass: installed encoder hook");
   Ok(())
}

fn install_pacer(image: &Image<'static>) -> Result<(), String> {
   let found = desktop_stream_quality::pacer_drain(image)?;
   // SAFETY: the locator verifies the two field loads in the rate getter,
   // and installation runs before the pacer starts.
   let rate_trampoline = unsafe {
      hook_relative_entry(
         image,
         found.media_rate,
         desktop_stream_quality::PACER_MEDIA_RATE_HEAD,
         pacer_media_rate as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   // SAFETY: the trampoline takes the native pacer reference and returns a
   // signed rate in bits per second.
   let original_rate = unsafe { std::mem::transmute::<usize, PacerMediaRate>(rate_trampoline) };
   let _ = PACER_MEDIA_RATE.set(original_rate);
   let entry = desktop_stream_quality::PACER_ENTRY;
   // SAFETY: this runs at startup and the locator verified the prologue and
   // the rate field written by the native update.
   let trampoline = unsafe {
      image.hook_verified_entry(
         found.entry,
         entry.pattern,
         entry.len,
         update_pacer as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   // SAFETY: the trampoline takes the native pacer reference and timestamp.
   let original = unsafe { std::mem::transmute::<usize, UpdatePacer>(trampoline) };
   let _ = PACER.set((original, found.base, found.rate));
   log::info!("pacer drain: installed native pacing hook");
   Ok(())
}

extern "C" fn pacer_media_rate(state: *const i64) -> i64 {
   // SAFETY: the caller passes the live native pacer reference.
   let native = unsafe { PACER_MEDIA_RATE.wait()(state) };
   let mbps = PACER_MBPS.load(Ordering::Relaxed);
   // The sender caps the adjusted rate before scheduling media packets.
   if native > 0 && mbps != 0 {
      native.max(i64::from(mbps) * 1_000_000)
   } else {
      native
   }
}

pub fn frame_drop_available() -> bool {
   FRAME_DROP_READY.load(Ordering::Relaxed)
}

pub fn pacer_available() -> bool {
   PACER.get().is_some()
}

pub fn set_frame_drop(bypass: bool) {
   BYPASS_FRAME_DROP.store(bypass && frame_drop_available(), Ordering::Relaxed);
}

pub fn set_pacer_drain(mbps: u32) {
   if matches!(mbps, 0 | 5 | 10 | 15 | 20) {
      PACER_MBPS.store(mbps, Ordering::Relaxed);
   }
}

extern "C" fn drop_frame(state: *mut u8) -> bool {
   // SAFETY: the redirected calls pass the predicate's original state pointer.
   let drop = unsafe { FRAME_DROP.wait()(state) };
   drop && !BYPASS_FRAME_DROP.load(Ordering::Relaxed)
}

extern "C" fn update_pacer(state: *mut i64, now: i64) {
   let &(original, base_offset, rate_offset) = PACER.wait();
   let mbps = PACER_MBPS.load(Ordering::Relaxed);
   // SAFETY: the native update borrows this pacer exclusively and assigns
   // its signed 64-bit adjusted rate from the verified base rate field.
   unsafe {
      original(state, now);
      if mbps != 0 {
         let rate = state.byte_add(rate_offset);
         let base = state.byte_add(base_offset).read_unaligned();
         // Preserve the native rate increase when the pacer needs to catch up.
         if base > 0 && rate.read_unaligned() == base {
            rate.write_unaligned(i64::from(mbps) * 1_000_000);
         }
      }
   }
}

extern "C" fn serialize_video(
   out: *mut u8,
   quality: *const [i32; 7],
   serializer: *mut u8,
) -> *mut u8 {
   let (original, fields) = VIDEO.wait();
   let settings = video_override();
   // SAFETY: the serializer synchronously borrows a verified seven-word value.
   // Override a copy so neither the caller's preset nor its resolution changes.
   unsafe {
      let Some(settings) = settings else {
         return original(out, quality, serializer);
      };
      // The degradation mode may leave padding in the first word.
      let mut local = quality
         .cast::<[std::mem::MaybeUninit<i32>; 7]>()
         .read_unaligned();
      local[fields.minimum].write(settings.minimum);
      local[fields.target].write(settings.target);
      local[fields.maximum].write(settings.maximum);
      if settings.fps != 0 {
         local[fields.fps].write(settings.fps);
      }
      original(out, (&raw const local).cast(), serializer)
   }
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
