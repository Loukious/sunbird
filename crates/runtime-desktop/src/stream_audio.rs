//! Outgoing system audio on the Windows screen-share connection.

use std::{
   cell::Cell,
   sync::{
      OnceLock,
      atomic::{
         AtomicBool,
         AtomicU32,
         Ordering,
      },
   },
};

use phoenix_hook::{
   image::Image,
   x86::redirect_call,
};
use phoenix_sigs::desktop_stream_quality::SharedAudio;

type ProcessAudio = unsafe extern "C" fn(*mut u8, u8, usize, *const u8, *mut u8);
type Encode = unsafe extern "C" fn(*mut u8, *mut u8, *const f32, usize, *mut u8, usize) -> *mut u8;
type OpusControl = unsafe extern "C" fn(*mut [i32; 2], *mut u8, u32, i32) -> *mut [i32; 2];

const OPUS_SET_BITRATE: u32 = 4002;
const OPUS_SET_FORCE_CHANNELS: u32 = 4022;

struct Hooks {
   fields:  SharedAudio,
   process: ProcessAudio,
   encode:  Encode,
   control: OpusControl,
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();
static READY: AtomicBool = AtomicBool::new(false);
static SETTINGS: AtomicU32 = AtomicU32::new(0);

thread_local! {
   static SHARED_ENCODER: Cell<*mut u8> = const { Cell::new(std::ptr::null_mut()) };
}

pub fn available() -> bool {
   READY.load(Ordering::Acquire)
}

pub fn configure(kbps: u32, channels: &str) -> bool {
   if !matches!(kbps, 0 | 48 | 64 | 96 | 128 | 160 | 192 | 256 | 320 | 384) {
      return false;
   }
   let channels = match channels {
      "auto" => 0,
      "mono" => 1,
      "stereo" => 2,
      _ => return false,
   };
   SETTINGS.store((channels << 16) | kbps, Ordering::Relaxed);
   true
}

pub fn reset() {
   SETTINGS.store(0, Ordering::Relaxed);
}

pub fn install(image: &Image<'static>) -> Result<(), String> {
   let opus = phoenix_sigs::desktop_voice::bitrate(image)?;
   let fields = phoenix_sigs::desktop_stream_quality::shared_audio(image, &opus)?;
   // SAFETY: the locator checks the soundshare call, the Opus method in its
   // vtable and the control wrapper's arguments. All hooks are installed before
   // the media engine starts.
   unsafe {
      let _ = HOOKS.set(Hooks {
         process: std::mem::transmute::<usize, ProcessAudio>(fields.process),
         encode: std::mem::transmute::<usize, Encode>(fields.encode),
         control: std::mem::transmute::<usize, OpusControl>(fields.control),
         fields,
      });
      let fields = &HOOKS.wait().fields;
      redirect_call(
         image,
         fields.call,
         fields.process,
         process_audio as *const () as usize,
      )
      .map_err(|err| err.to_string())?;
      image
         .swap_words(&[(fields.encode_slot, encode as *const () as usize)])
         .map_err(|err| err.to_string())?;
   }
   READY.store(true, Ordering::Release);
   log::info!("screen-share audio: installed local Opus bitrate and channel controls");
   Ok(())
}

extern "C" fn process_audio(
   state: *mut u8,
   active: u8,
   time: usize,
   clock: *const u8,
   connection: *mut u8,
) {
   let hooks = HOOKS.wait();
   let fields = &hooks.fields;
   // SAFETY: the native soundshare tick owns the state and its encoder for this
   // call.
   unsafe {
      let encoder = if available()
         && active == 1
         && SETTINGS.load(Ordering::Relaxed) != 0
         && state.add(fields.vtable).cast::<usize>().read_unaligned() == fields.opus_vtable
      {
         state.add(fields.encoder).cast::<*mut u8>().read_unaligned()
      } else {
         std::ptr::null_mut()
      };
      SHARED_ENCODER.with(|current| {
         let previous = current.replace(encoder);
         (hooks.process)(state, active, time, clock, connection);
         current.set(previous);
      });
   }
}

extern "C" fn encode(
   output: *mut u8,
   encoder: *mut u8,
   pcm: *const f32,
   samples: usize,
   packet: *mut u8,
   capacity: usize,
) -> *mut u8 {
   let hooks = HOOKS.wait();
   // SAFETY: this is the native Opus encoder method. Restrict overrides to the
   // exact encoder passed by the soundshare tick, and preserve the native
   // option fields across each call.
   unsafe {
      if SHARED_ENCODER.with(Cell::get) != encoder {
         return (hooks.encode)(output, encoder, pcm, samples, packet, capacity);
      }
      let settings = SETTINGS.load(Ordering::Relaxed);
      let bitrate = i32::from((settings & 0xFFFF) as u16) * 1000;
      let channels = (settings >> 16) as u16;
      let fields = &hooks.fields;
      let opus = encoder
         .add(fields.opus_state)
         .cast::<*mut i32>()
         .read_unaligned();
      let inputs = encoder
         .add(fields.channel_count)
         .cast::<u16>()
         .read_unaligned();
      if opus.is_null() || !matches!(inputs, 1 | 2) {
         return (hooks.encode)(output, encoder, pcm, samples, packet, capacity);
      }
      let mut control_result = [0; 2];
      let rate_field = opus.byte_add(fields.bitrate);
      let channel_field = opus.byte_add(fields.channels);
      let saved_rate = rate_field.read_unaligned();
      let saved_channels = channel_field.read_unaligned();
      let set_rate = bitrate != 0 && bitrate != saved_rate;
      let set_channels =
         channels != 0 && channels <= inputs && i32::from(channels) != saved_channels;
      if set_rate {
         (hooks.control)(&raw mut control_result, encoder, OPUS_SET_BITRATE, bitrate);
      }
      if set_channels {
         (hooks.control)(
            &raw mut control_result,
            encoder,
            OPUS_SET_FORCE_CHANNELS,
            i32::from(channels),
         );
      }
      let result = (hooks.encode)(output, encoder, pcm, samples, packet, capacity);
      if set_rate {
         rate_field.write_unaligned(saved_rate);
      }
      if set_channels {
         channel_field.write_unaligned(saved_channels);
      }
      result
   }
}
