//! Encoder, pacer and microphone code in `discord_media_core.dll`, which
//! Desktop Phoenix on Windows runs in its own process, `discord_media.exe`.

use phoenix_hook::{
   image::Image,
   pattern::Pattern,
   x86::{
      Abi,
      call_target,
      disasm,
   },
};

use crate::{
   Found,
   one,
};

pub const LIBRARY: &str = "discord_media_core.dll";
pub const PROCESS: &str = "discord_media.exe";

/// The stream sender. Its field offsets are into the state every function here
/// takes, and `minimum`, `target` and `maximum` follow `fps`.
#[derive(Clone, Copy, Debug)]
pub struct Sender {
   /// `(state, seconds, nanos)`: sends the rate limits to the allocator.
   pub configure:    usize,
   /// `(out: *mut [i64; 3], state) -> out`: minimum, start and maximum rate.
   pub limits:       usize,
   /// The one call of `tick(state, seconds, nanos, context, span)`.
   pub tick_call:    usize,
   /// `(encoder, command, seconds, nanos)`, where `encoder` is in the state.
   pub command:      usize,
   /// The calls of `command` that carry new video options and a new keyframe
   /// interval.
   pub options_call: usize,
   pub keyframe_call: usize,
   /// The two calls that give the encoder its bitrate, for an encoder on this
   /// thread and on its own.
   pub rate_calls:   [usize; 2],
   pub encoder:      usize,
   pub active:       usize,
   pub screen:       usize,
   pub fps:          usize,
   /// `Option<u32>` of the bitrate last sent to the encoder.
   pub sent_rate:    usize,
   /// `i64` most the network lets the encoder use.
   pub network:      usize,
}

const CONFIGURE: Pattern = Pattern::new(
   "55 41 57 41 56 41 55 41 54 56 57 53 48 81 EC ?? ?? 00 00 48 8D AC 24 ?? ?? 00 00 48 C7 85 ?? \
    ?? 00 00 FE FF FF FF 44 89 C3 48 89 95 ?? ?? 00 00 48 89 CE 0F B6 B9 ?? ?? 00 00 40 80 FF 01",
);
const CONFIGURE_SCREEN: usize = 54;
const CONFIGURE_BOUNDS: Pattern = Pattern::new(
   "48 63 86 ?? ?? 00 00 48 85 C0 4C 0F 4F F8 48 63 86 ?? ?? 00 00 48 85 C0 4C 0F 4F E8",
);
const CONFIGURE_TARGET: Pattern =
   Pattern::new("48 63 86 ?? ?? 00 00 48 85 C0 4C 0F 4F F0 4C 89 F1 4C 89 E2 E8");
const LIMITS: Pattern = Pattern::new(
   "56 57 53 48 83 EC ?? 48 89 D7 48 89 CE 83 BA ?? ?? 00 00 01 75 ?? 48 8B 8F ?? ?? 00 00 48 81 \
    F9 80 96 98 00",
);
const LIMITS_FLAGS: Pattern = Pattern::new(
   "80 BF ?? ?? 00 00 01 75 ?? 8B 87 ?? ?? 00 00 41 89 C0 80 BF ?? ?? 00 00 00 74 ?? 85 C0 7F",
);
const LIMITS_RESULT: Pattern =
   Pattern::new("48 89 3E 48 89 46 08 48 89 5E 10 48 83 C4 ?? 5B 5F 5E C3");
// Copies the six option words into the state, then into command 2.
const OPTIONS: Pattern = Pattern::new(
   "48 89 81 ?? ?? 00 00 66 0F 7F 81 ?? ?? 00 00 48 81 C1 ?? ?? 00 00 48 B8 02 00 00 00 00 00 00 \
    80 48 89 85 ?? ?? 00 00 C6 85 ?? ?? 00 00 00 48 8D 95 ?? ?? 00 00 49 89 D8 44 8B 8D ?? ?? 00 \
    00 E8 ?? ?? ?? ??",
);
const OPTIONS_CALL: usize = 63;
const OPTIONS_CONFIGURE: Pattern = Pattern::new("48 89 DA 44 8B 85 ?? ?? 00 00 E8 ?? ?? ?? ??");
const KEYFRAME: Pattern = Pattern::new(
   "48 8D 88 ?? ?? 00 00 89 B5 ?? ?? 00 00 48 B8 04 00 00 00 00 00 00 80 48 89 85 ?? ?? 00 00 C6 \
    85 ?? ?? 00 00 00 48 8D 95 ?? ?? 00 00 49 89 D8 44 8B 8D ?? ?? 00 00 E8 ?? ?? ?? ??",
);
const KEYFRAME_CALL: usize = 54;
const COMMAND: Pattern = Pattern::new("48 83 39 FE 75 09 48 8B 49 08 E9 ?? ?? ?? ?? E9 ?? ?? ?? ??");
// Notes the rate as sent, then puts it in command 8 as `Some(rate)`.
const RATE: Pattern = Pattern::new(
   "41 C7 83 ?? ?? 00 00 01 00 00 00 41 89 83 ?? ?? 00 00 49 89 8B ?? ?? 00 00 C7 85 ?? ?? 00 00 \
    01 00 00 00 89 85 ?? ?? 00 00 48 B8 08 00 00 00 00 00 00 80 48 89 85 ?? ?? 00 00 49 83 BB ?? \
    ?? 00 00 FE 75 ?? 49 8B 8B ?? ?? 00 00 48 8D 95 ?? ?? 00 00 49 89 F8 E8 ?? ?? ?? ?? EB ?? 48 \
    8D 95 ?? ?? 00 00 48 8B 8D ?? ?? 00 00 E8 ?? ?? ?? ??",
);
const RATE_CALLS: [usize; 2] = [85, 106];
const NETWORK: Pattern = Pattern::new("48 39 F7 48 0F 4C F7 49 89 B7 ?? ?? 00 00");
const TICK_CALL: Pattern = Pattern::new(
   "48 89 44 24 20 4C 89 F1 48 8B 95 ?? ?? 00 00 45 89 F8 4C 8B 8D ?? ?? 00 00 E8 ?? ?? ?? ??",
);

fn body<'a>(image: &'a Image<'_>, at: usize) -> Found<&'a [u8]> {
   image
      .function_bounds(at)
      .filter(|&(start, _)| start == at)
      .and_then(|(start, end)| image.read(start, end - start))
      .ok_or_else(|| format!("{at:#x} is not a function"))
}

fn call(image: &Image<'_>, at: usize) -> Found<usize> {
   image
      .read(at, 5)
      .and_then(|code| call_target(image, code, at))
      .filter(|&(len, _)| len == 5)
      .map(|(_, target)| target)
      .ok_or_else(|| format!("{at:#x} is not a call"))
}

fn field(image: &Image<'_>, at: usize) -> Found<usize> {
   image
      .read_u32(at)
      .and_then(|offset| usize::try_from(offset).ok())
      .filter(|offset| (1..0x1_0000).contains(offset))
      .ok_or_else(|| "invalid engine field".to_owned())
}

fn literal(image: &Image<'_>, at: usize) -> Option<usize> {
   disasm(image.read(at, 7)?, at, 1).first()?.target
}

pub fn sender(image: &Image<'_>) -> Found<Sender> {
   windows(image)?;
   let configure = one("sender rate update", &image.scan(CONFIGURE))?;
   let code = body(image, configure)?;
   let bounds = configure + one("sender rate bounds", &CONFIGURE_BOUNDS.find_in(code))?;
   let start_rate = configure + one("sender start rate", &CONFIGURE_TARGET.find_in(code))?;
   let screen = field(image, configure + CONFIGURE_SCREEN)?;
   let maximum = field(image, bounds + 3)?;
   let minimum = field(image, bounds + 17)?;
   let target = field(image, start_rate + 3)?;
   let fps = minimum.wrapping_sub(4);

   let limits = one("sender rate limits", &image.scan(LIMITS))?;
   let code = body(image, limits)?;
   let flags = limits + one("sender flags", &LIMITS_FLAGS.find_in(code))?;
   one("sender rate limit result", &LIMITS_RESULT.find_in(code))?;
   let active = field(image, flags + 2)?;

   let options = one("sender video options", &image.scan(OPTIONS))?;
   let options_call = options + OPTIONS_CALL;
   let command = call(image, options_call)?;
   let encoder = field(image, options + 18)?;
   let after = image
      .read(options_call + 5, 48)
      .ok_or("missing sender options end")?;
   let configured = one("sender options update", &OPTIONS_CONFIGURE.find_in(after))?;
   let keyframe = one("sender keyframe interval", &image.scan(KEYFRAME))?;
   let keyframe_call = keyframe + KEYFRAME_CALL;
   let stub = image.read(command, 20).ok_or("missing encoder command")?;
   if COMMAND.find_in(stub) != [0] {
      return Err("encoder command entry changed".into());
   }

   let rate = one("encoder bitrate command", &image.scan(RATE))?;
   let rate_calls = RATE_CALLS.map(|at| rate + at);
   let jump = |at| disasm(image.read(at, 5)?, at, 1).first()?.target;
   let tick = image
      .function_containing(rate)
      .ok_or("missing sender tick bounds")?;
   let network = one("encoder network limit", &NETWORK.find_in(body(image, tick)?))?;
   let ticks = image
      .scan(TICK_CALL)
      .into_iter()
      .map(|at| at + 25)
      .filter(|&at| call(image, at) == Ok(tick))
      .collect::<Vec<_>>();
   if target != minimum + 4
      || maximum != minimum + 8
      || field(image, options + 3)? != target
      || field(image, options + 11)? != minimum.wrapping_sub(12)
      || field(image, flags + 11)? != maximum
      || field(image, flags + 20)? != screen
      || call(image, options_call + 5 + configured + 10)? != configure
      || field(image, keyframe + 3)? != encoder
      || call(image, keyframe_call)? != command
      || field(image, rate + 14)? != field(image, rate + 3)? + 4
      || field(image, rate + 61)? != encoder
      || jump(command + 10) != Some(call(image, rate_calls[0])?)
      || jump(command + 15) != Some(call(image, rate_calls[1])?)
   {
      return Err("sender layout changed".into());
   }
   Ok(Sender {
      configure,
      limits,
      tick_call: one("sender tick call", &ticks)?,
      command,
      options_call,
      keyframe_call,
      rate_calls,
      encoder,
      active,
      screen,
      fps,
      sent_rate: field(image, rate + 3)?,
      network: field(image, tick + network + 10)?,
   })
}

/// The software encoder's frame dropper. Each frame sets whether it is on,
/// then calls its leak step.
#[derive(Clone, Copy, Debug)]
pub struct FrameDrop {
   /// The call of `leak(dropper)`.
   pub call:    usize,
   /// The on switch, from the dropper `leak` takes.
   pub enabled: usize,
}

const FRAME_DROP: Pattern = Pattern::new(
   "48 8D 8F ?? ?? 00 00 44 88 AF ?? ?? 00 00 E8 ?? ?? ?? ?? 45 84 F6 0F 85 ?? ?? ?? ?? 45 84 ED \
    0F 84 ?? ?? ?? ?? 80 BF ?? ?? 00 00 01 0F 85",
);
const FRAME_DROP_MESSAGE: &[u8] = b"frame dropped by the frame dropper (encoder over target)";

pub fn frame_drop(image: &Image<'_>) -> Found<FrameDrop> {
   windows(image)?;
   let site = one("frame dropper", &image.scan(FRAME_DROP))?;
   let dropper = field(image, site + 3)?;
   let enabled = field(image, site + 10)?;
   let start = image
      .function_containing(site)
      .ok_or("missing encoder function")?;
   let named = disasm(body(image, start)?, start, usize::MAX).iter().any(|line| {
      line.text.starts_with("lea ")
         && line
            .target
            .and_then(|text| image.read(text, FRAME_DROP_MESSAGE.len()))
            == Some(FRAME_DROP_MESSAGE)
   });
   if !named || field(image, site + 39)? != enabled || !(1..0x100).contains(&enabled.wrapping_sub(dropper))
   {
      return Err("frame dropper changed".into());
   }
   Ok(FrameDrop {
      call:    site + 14,
      enabled: enabled - dropper,
   })
}

/// The packet pacer.
#[derive(Clone, Copy, Debug)]
pub struct Pacer {
   /// `(pacer, now)`: sets the media rate to the pacing rate, or higher when
   /// the queue is long.
   pub update:  usize,
   /// `i64` pacing rate.
   pub base:    usize,
   /// `i64` most the media rate may reach.
   pub ceiling: usize,
   /// `i64` media rate.
   pub rate:    usize,
}

const PACER: Pattern = Pattern::new(
   "41 56 56 57 53 48 83 EC ?? 48 8B 81 ?? ?? 00 00 48 89 81 ?? ?? 00 00 80 B9 ?? ?? 00 00 01 0F \
    85 ?? ?? ?? ?? 48 89 D3 48 89 CE",
);
const PACER_RAISE: Pattern =
   Pattern::new("48 3B 86 ?? ?? 00 00 7E ?? 48 89 86 ?? ?? 00 00");
const PACER_BUDGET: Pattern = Pattern::new(
   "48 8B 8E ?? ?? 00 00 4C 8B BE ?? ?? 00 00 48 8B 96 ?? ?? 00 00 E8 ?? ?? ?? ?? 48 89 C1 48 89 \
    FA",
);
const MINIMUM: Pattern = Pattern::new("48 89 D0 48 39 D1 48 0F 4C C1 C3");

pub fn pacer(image: &Image<'_>) -> Found<Pacer> {
   windows(image)?;
   let update = one("pacer rate update", &image.scan(PACER))?;
   let code = body(image, update)?;
   let base = field(image, update + 12)?;
   let rate = field(image, update + 19)?;
   let raise = update + one("pacer queue rate", &PACER_RAISE.find_in(code))?;
   let budgets = image
      .scan(PACER_BUDGET)
      .into_iter()
      .filter(|&at| {
         field(image, at + 3) == Ok(rate)
            && call(image, at + 21).is_ok_and(|minimum| {
               image
                  .read(minimum, 11)
                  .is_some_and(|code| MINIMUM.find_in(code) == [0])
            })
      })
      .collect::<Vec<_>>();
   let ceiling = field(image, one("pacer media budget", &budgets)? + 17)?;
   if field(image, raise + 3)? != base
      || field(image, raise + 12)? != rate
      || [base, ceiling, rate].iter().any(|at| !at.is_multiple_of(8))
      || ceiling == base
      || ceiling == rate
   {
      return Err("pacer layout changed".into());
   }
   Ok(Pacer {
      update,
      base,
      ceiling,
      rate,
   })
}

/// The Opus encoder's methods and the shared-audio tick that uses one.
#[derive(Clone, Copy, Debug)]
pub struct Opus {
   /// The vtable slots of `set_bitrate(encoder, u32)` and `encode(out, encoder,
   /// pcm, samples, packet, capacity) -> out`.
   pub bitrate_slot: usize,
   pub encode_slot:  usize,
   /// libopus' `opus_encoder_ctl(state, request, ...)`.
   pub control:      usize,
   /// The `OpusEncoder*` and the `u16` channel count in an encoder.
   pub state:        usize,
   pub channels:     usize,
   /// The one call of the shared-audio tick, which takes four arguments.
   pub shared_call:  usize,
}

const OPUS_SET_BITRATE: Pattern = Pattern::new(
   "48 83 EC ?? 85 D2 74 ?? 48 89 C8 81 FA FF FF FF 7F 41 B9 FF FF FF 7F 44 0F 42 CA 48 8D 4C 24 \
    ?? 48 89 C2 41 B8 02 00 00 00 E8 ?? ?? ?? ?? 90 48 83 C4 ?? C3",
);
const OPUS_CONTROL: Pattern =
   Pattern::new("48 8B 4A ?? BA A2 0F 00 00 45 89 C8 E8 ?? ?? ?? ?? B9 FF FF FF FF");
const OPUS_ENCODE: Pattern = Pattern::new(
   "56 57 53 48 83 EC ?? 48 89 D7 48 89 CE 0F 28 84 24 ?? 00 00 00 0F 11 44 24 20 48 8D 4C 24 ?? \
    E8",
);
const OPUS_CHANNELS: Pattern = Pattern::new("0F B7 41 ?? C3");
const SHARED_ENCODE: Pattern = Pattern::new(
   "48 8B 40 38 C6 85 ?? ?? 00 00 01 0F 11 44 24 20 48 8D 8D ?? ?? 00 00 4D 89 E0 4D 89 F1 FF 15",
);
const SHARED_CALL: Pattern =
   Pattern::new("4C 89 F1 48 8B 95 ?? ?? 00 00 4C 8B 85 ?? ?? 00 00 49 89 D9 E8 ?? ?? ?? ?? 90");
const SHARED_MESSAGE: &[u8] = b"soundshare audio detected";
const WORD: usize = size_of::<u64>();

pub fn opus(image: &Image<'_>) -> Found<Opus> {
   windows(image)?;
   let setter = one("Opus bitrate method", &image.scan(OPUS_SET_BITRATE))?;
   let bitrate_slot = one("Opus bitrate slot", &image.pointers_to(setter))?;
   let wrapper = call(image, setter + 41)?;
   let site = wrapper
      + one(
         "OPUS_SET_BITRATE",
         &OPUS_CONTROL.find_in(body(image, wrapper)?),
      )?;
   let encode_slot = bitrate_slot - WORD;
   let method = |slot: usize, len: usize| {
      image
         .read_usize(slot)
         .and_then(|method| image.read(method, len))
         .ok_or("missing Opus method")
   };
   let channels = method(bitrate_slot - 3 * WORD, 5)?;
   if OPUS_ENCODE.find_in(method(encode_slot, 32)?) != [0] || OPUS_CHANNELS.find_in(channels) != [0]
   {
      return Err("Opus encoder methods changed".into());
   }
   let ticks = image
      .scan(SHARED_ENCODE)
      .into_iter()
      .filter_map(|at| image.function_containing(at))
      .filter(|&tick| {
         let calls = |start: usize| {
            body(image, start).map_or_else(
               |_| Vec::new(),
               |code| {
                  disasm(code, start, usize::MAX)
                     .into_iter()
                     .filter_map(|line| Some((line.text.starts_with("call "), line.target?)))
                     .collect::<Vec<_>>()
               },
            )
         };
         calls(tick).into_iter().any(|(is_call, callee)| {
            is_call
               && calls(callee)
                  .into_iter()
                  .any(|(_, text)| image.read(text, SHARED_MESSAGE.len()) == Some(SHARED_MESSAGE))
         })
      })
      .collect::<Vec<_>>();
   let tick = one("shared audio tick", &ticks)?;
   let sites = image
      .scan(SHARED_CALL)
      .into_iter()
      .map(|at| at + 20)
      .filter(|&at| call(image, at) == Ok(tick))
      .collect::<Vec<_>>();
   Ok(Opus {
      bitrate_slot,
      encode_slot,
      control: call(image, site + 12)?,
      state: usize::from(image.read(site + 3, 1).ok_or("missing Opus state")?[0]),
      channels: usize::from(channels[3]),
      shared_call: one("shared audio call", &sites)?,
   })
}

/// Where microphone audio goes mono.
#[derive(Clone, Copy, Debug)]
pub struct Downmix {
   /// `(out, state, channels, rate) -> out`: sets capture processing up.
   pub setup:        usize,
   /// The flag in `state` that keeps every channel.
   pub multichannel: usize,
}

const DOWNMIX: Pattern = Pattern::new(
   "41 0A 84 24 ?? ?? 00 00 45 0F B6 84 24 ?? ?? 00 00 49 83 FE 02 41 0F 93 C1 41 80 F0 01 45 20 \
    C8 41 20 C0 45 88 84 24 ?? ?? 00 00",
);
const DOWNMIX_SETUP: Pattern = Pattern::new("44 89 CB 4D 89 C6 49 89 D4 48 89 CE");

pub fn downmix(image: &Image<'_>) -> Found<Downmix> {
   windows(image)?;
   let site = one("microphone downmix", &image.scan(DOWNMIX))?;
   let setup = image
      .function_containing(site)
      .ok_or("missing microphone setup")?;
   one(
      "microphone setup arguments",
      &DOWNMIX_SETUP.find_in(&body(image, setup)?[..64]),
   )?;
   Ok(Downmix {
      setup,
      multichannel: field(image, site + 13)?,
   })
}

/// Microphone processing. Audio blocks hold planar `f32` samples.
#[derive(Clone, Copy, Debug)]
pub struct Microphone {
   /// The call of `process(out, state, audio, context) -> out`.
   pub process_call: usize,
   /// `(filter, audio)`: the high-pass filter as a node and in capture.
   pub node:         usize,
   pub capture:      usize,
   /// The call of `filter(state, samples, count)` for one channel.
   pub channel_call: usize,
   /// An audio block's sample pointer, their count, its rate (16 kHz times one
   /// more than this byte) and its channel count.
   pub samples:      usize,
   pub len:          usize,
   pub rate:         usize,
   pub channels:     usize,
}

const FILTER_NAME: Pattern = Pattern::new("48 8D 05 ?? ?? ?? ?? BA 10 00 00 00 C3");
/// From a node's name method to its process method.
const NODE_PROCESS: usize = 6 * WORD;
const NODE_CHANNELS: Pattern =
   Pattern::new("48 83 EC ?? 48 8B 41 10 4C 8B 62 ?? 4C 39 E0 4C 0F 42 E0");
const CAPTURE_FILTER: Pattern = Pattern::new(
   "48 83 BB ?? ?? 00 00 FF 66 41 0F 28 C0 0F 84 ?? ?? ?? ?? 48 8D 8B ?? ?? 00 00 48 89 FA E8 ?? \
    ?? ?? ?? 90 83 BB",
);
// Applies a gain to every channel, which reads the whole audio block.
const BLOCK: Pattern = Pattern::new(
   "0F B6 47 ?? 4C 8D 14 80 45 89 D3 41 C1 E3 05 49 81 C3 A0 00 00 00 48 89 C8 49 F7 E3 70 ?? 4C \
    01 D8 72 ?? 48 3B 47 ?? 77 ?? 48 8B 47 ??",
);
const CHANNEL_FILTER: Pattern = Pattern::new(
   "41 B8 A0 00 00 00 4C 89 F1 4C 89 FA E8 ?? ?? ?? ?? 49 81 C7 80 02 00 00 49 83 C6 20",
);
const PROCESS_CALL: Pattern =
   Pattern::new("48 89 F9 48 89 F2 45 31 C9 E8 ?? ?? ?? ?? 48 89 F8");
const PROCESS_ENTRY: Pattern = Pattern::new(
   "41 57 41 56 56 57 55 53 48 83 EC ?? 4C 89 C3 48 89 D7 48 89 CE 4C 8B B2 ?? ?? 00 00 0F B6 AA \
    ?? ?? 00 00 49 8B 40 ?? 41 0F B6 48 ??",
);

pub fn microphone(image: &Image<'_>) -> Found<Microphone> {
   windows(image)?;
   let nodes = image
      .scan(FILTER_NAME)
      .into_iter()
      .filter(|&at| {
         literal(image, at).and_then(|name| image.read(name, 16)) == Some(b"high_pass_filter")
      })
      .flat_map(|at| image.pointers_to(at))
      .filter_map(|slot| image.read_usize(slot + NODE_PROCESS))
      .collect::<Vec<_>>();
   let node = one("high-pass filter node", &nodes)?;
   let channels = one(
      "high-pass filter channels",
      &NODE_CHANNELS.find_in(&body(image, node)?[..64]),
   )?;
   let channels = usize::from(body(image, node)?[channels + 11]);
   let site = one("capture high-pass filter", &image.scan(CAPTURE_FILTER))?;
   let capture = call(image, site + 29)?;
   let caller = image
      .function_containing(site)
      .ok_or("missing capture processing")?;
   let code = body(image, caller)?;
   let block = &code[one("microphone audio block", &BLOCK.find_in(code))?..];
   let [rate, len, samples] = [3, 38, 44].map(|at| usize::from(block[at]));
   let channel = one("channel high-pass filter", &image.scan(CHANNEL_FILTER))? + 12;
   let kernel = call(image, channel)?;
   let runs_kernel = |at| {
      body(image, at).is_ok_and(|code| {
         disasm(code, at, usize::MAX)
            .iter()
            .any(|line| line.text.starts_with("call ") && line.target == Some(kernel))
      })
   };
   let processes = image
      .scan(PROCESS_CALL)
      .into_iter()
      .map(|at| at + 9)
      .filter(|&at| {
         call(image, at)
            .ok()
            .and_then(|process| image.read(process, 44))
            .is_some_and(|code| {
               PROCESS_ENTRY.find_in(code) == [0] && usize::from(code[43]) == rate
            })
      })
      .collect::<Vec<_>>();
   if !runs_kernel(node)
      || !runs_kernel(capture)
      || field(image, site + 3)? != field(image, site + 22)?
      || len != samples + WORD
      || len >= rate
      || rate >= channels
   {
      return Err("microphone processing changed".into());
   }
   Ok(Microphone {
      process_call: one("microphone processing call", &processes)?,
      node,
      capture,
      channel_call: channel,
      samples,
      len,
      rate,
      channels,
   })
}

fn windows(image: &Image<'_>) -> Found<()> {
   (Abi::of(image) == Abi::Win64)
      .then_some(())
      .ok_or_else(|| "the media engine is only mapped on Windows".to_owned())
}
