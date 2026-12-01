//! Desktop Phoenix's supported screen-share quality presets.

use phoenix_hook::{
   image::Image,
   pattern::Pattern,
   x86::{
      Abi,
      call_target,
      disasm,
      relocatable,
   },
};

use crate::{
   Found,
   desktop::Prologue,
   one,
};

pub const PROLOGUE: Prologue = Prologue {
   pattern: Pattern::new("56 57 55 53 44 8B 54 24 50 44 8B 5C 24 48"),
   len:     14,
};

const CHECK: Pattern = Pattern::new(
   "56 57 55 53 44 8B 54 24 50 44 8B 5C 24 48 0F B6 59 ?? F6 41 ?? 01 0F 84 ?? ?? ?? ?? B9 0C 00 \
    00 00 48 8D 35 ?? ?? ?? ??",
);

// Each accepted resolution/FPS/mode tuple occupies 16 bytes. The loop starts
// at the tier member (+12) and advances by one row until its end sentinel.
const NEXT_QUALITY: Pattern = Pattern::new("48 83 C1 10 48 81 F9 ?? ?? ?? ??");
const CHECK_BOOST: Pattern = Pattern::new("40 80 FD 01 75 ?? 84 D2 74 ?? 44 3A 44 31 FE 72 ??");
const TIER_OFFSET: usize = 12;
const ROW_SIZE: usize = 16;

pub const VIDEO_QUALITY_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("41 56 56 57 53 48 83 EC ?? 4C 89 C0 48 89 D7"),
   len:     15,
};
const VIDEO_QUALITY: Pattern = Pattern::new(
   "41 56 56 57 53 48 83 EC ?? 4C 89 C0 48 89 D7 48 89 CE 48 8D 5C 24 ?? 41 B8 07 00 00 00",
);
const VIDEO_FIELD: Pattern = Pattern::new(
   "48 8D 47 ?? 48 89 44 24 20 4C 8D 05 ?? ?? ?? ?? 48 8D 5C 24 ?? 48 8D 54 24 ?? 41 B9 ?? 00 00 \
    00 48 89 D9 E8 ?? ?? ?? ??",
);
const QUALITY_COMMAND: Pattern = Pattern::new(
   "4C 8D 05 ?? ?? ?? ?? 4C 8D 74 24 ?? 41 B9 07 00 00 00 4C 89 F1 48 89 FA E8 ?? ?? ?? ?? 49 8B \
    06 48 83 F8 FE 75 ?? 4C 8D 74 24 ?? 4C 89 F1 48 89 DA 49 89 F8 E8 ?? ?? ?? ??",
);

pub const SEND_QUALITY_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("55 41 57 41 56 41 55 41 54 56 57 53 48 81 EC ?? ?? 00 00"),
   len:     19,
};
const SEND_QUALITY: Pattern = Pattern::new(
   "55 41 57 41 56 41 55 41 54 56 57 53 48 81 EC ?? ?? 00 00 48 8D AC 24 ?? ?? 00 00 48 C7 45 ?? \
    FE FF FF FF 44 89 C7 48 89 55 ?? 48 89 CB 40 8A B1 ?? ?? ?? ?? 40 80 FE 01",
);
const SEND_BOUNDS: Pattern = Pattern::new(
   "48 63 83 ?? ?? ?? ?? 48 85 C0 4C 0F 4F F8 48 63 83 ?? ?? ?? ?? 48 85 C0 4C 0F 4F E8",
);
const SEND_TARGET: Pattern =
   Pattern::new("48 63 83 ?? ?? ?? ?? 48 85 C0 4C 0F 4F F0 4C 89 F1 4C 89 E2 E8");
const SEND_ACTIVE: Pattern =
   Pattern::new("80 BB ?? ?? ?? ?? 01 75 ?? 80 BB ?? ?? ?? ?? 00 75 ?? 83 BB");
const SEND_CONFIG_COPY: Pattern =
   Pattern::new("48 8B 42 10 48 89 81 ?? ?? ?? ?? 0F 10 02 0F 11 81 ?? ?? ?? ?? 48 81 C1");
pub const SEND_OPTIONS_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("56 57 53 48 81 EC ?? ?? 00 00 44 89 CE 4C 89 C7 48 89 CB"),
   len:     19,
};
const SEND_OPTIONS_COMMAND: Pattern = Pattern::new(
   "48 BA 02 00 00 00 00 00 00 80 48 89 10 48 89 C2 49 89 F8 E8 ?? ?? ?? ?? 48 89 D9 48 89 FA 41 \
    89 F0 E8 ?? ?? ?? ??",
);

pub const SEND_CAP_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("56 57 53 48 83 EC ?? 48 89 D7 48 89 CE 83 BA ?? ?? ?? ?? 01"),
   len:     20,
};
const SEND_CAP: Pattern = Pattern::new(
   "56 57 53 48 83 EC ?? 48 89 D7 48 89 CE 83 BA ?? ?? ?? ?? 01 75 ?? 48 8B 8F ?? ?? ?? ?? B8 ?? \
    ?? ?? ?? 48 39 C1 48 0F 42 C1 E9 ?? ?? ?? ?? 8B 8F ?? ?? ?? ?? F3 0F 10 8F ?? ?? ?? ?? 80 BF \
    ?? ?? ?? ?? 01 75 ?? 41 B8 ?? ?? ?? ?? 80 BF ?? ?? ?? ?? 01",
);
const SEND_CAP_OVERRIDE: Pattern =
   Pattern::new("48 63 87 ?? ?? ?? ?? 48 85 C0 4C 0F 4F C0 EB ?? 45 31 C0 4C 8B 8F");
const SEND_CAP_RESULT: Pattern =
   Pattern::new("48 89 3E 48 89 46 08 48 89 5E 10 48 89 F0 48 83 C4 ?? 5B 5F 5E C3");
const SEND_RATE_REFRESH: Pattern =
   Pattern::new("48 89 F1 4C 89 F2 41 89 F8 E8 ?? ?? ?? ?? 0F B6 C3 0F B6 8E ?? ?? ?? ?? 84 DB");
const SEND_TICK: Pattern = Pattern::new(
   "48 89 44 24 20 48 89 F9 4C 89 F2 41 89 D8 4C 8B 8D ?? ?? ?? ?? E8 ?? ?? ?? ?? 90 C6 85",
);
const SEND_TICK_ENTRY: Pattern = Pattern::new(
   "55 41 57 41 56 41 55 41 54 56 57 53 48 81 EC ?? ?? 00 00 48 8D AC 24 ?? ?? 00 00 0F 29 B5 ?? \
    ?? ?? ?? 48 C7 85 ?? ?? ?? ?? FE FF FF FF 4C 89 8D ?? ?? ?? ?? 45 89 C5 48 89 D3 49 89 CF",
);
const TICK_RATE_INPUT: Pattern =
   Pattern::new("49 8D B7 ?? ?? ?? ?? 45 31 F6 41 80 BF ?? ?? ?? ?? 00 4D 8D A7");
const TICK_FPS: Pattern = Pattern::new("45 8B AF ?? ?? ?? ?? 45 8B 8F ?? ?? ?? ?? 6A 01 41 5A");
const TICK_RATE_LOG: Pattern =
   Pattern::new("4D 8D 87 ?? ?? ?? ?? 49 8D 97 ?? ?? ?? ?? 45 31 C9 41 80 BF");
pub const ENCODER_PARAMS_HEAD: usize = 17;
const ENCODER_PARAMS: Pattern = Pattern::new(
   "56 57 48 83 EC ?? 48 89 D7 48 89 CE E8 ?? ?? ?? ?? 80 BF ?? ?? ?? ?? 00 74 ?? 8A 87 ?? ?? ?? \
    ?? 3C 63",
);
const ENCODER_PARAMS_RATES: Pattern =
   Pattern::new("89 46 18 8B 4E 14 39 C8 0F 42 C8 89 4E 14 48 89 F0 48 83 C4 ?? 5F 5E C3");
const TICK_NETWORK_APPLY: Pattern = Pattern::new(
   "49 8B 87 ?? ?? ?? ?? F2 41 0F 10 B7 ?? ?? ?? ?? 49 83 A7 ?? ?? ?? ?? 00 48 83 F9 01 0F 85 ?? \
    ?? ?? ?? 31 F6 48 85 C0 48 0F 4F F0 4C 89 F9 E8 ?? ?? ?? ?? 48 39 F0 48 0F 42 F0 49 89 B7 ?? \
    ?? ?? ??",
);

#[derive(Clone, Copy)]
pub struct SendQuality {
   pub configure: usize,
   pub cap:       usize,
   pub options:   usize,
   pub tick:      usize,
   pub tick_call: usize,
   pub active:    usize,
   pub screen:    usize,
   pub fps:       usize,
   pub minimum:   usize,
   pub target:    usize,
   pub maximum:   usize,
}

pub struct EncoderQuality {
   pub parameters:    usize,
   pub screen:        usize,
   pub network_call:  usize,
   pub network_limit: usize,
}

const SHARE_AUDIO_TICK: Pattern = Pattern::new(
   "C6 85 ?? ?? 00 00 01 4C 89 64 24 20 4C 8D 8D ?? ?? 00 00 4C 89 F9 89 C2 4D 89 F0 E8 ?? ?? ?? \
    ?? 90 49 81 C4",
);
const SHARE_AUDIO_EVENT: Pattern =
   Pattern::new("48 8D 15 ?? ?? ?? ?? 48 89 55 ?? 48 C7 45 ?? 33 00 00 00 48 8D 55 ??");
const SHARE_AUDIO_EVENT_CALL: Pattern = Pattern::new(
   "48 8D B5 ?? ?? 00 00 48 89 F1 48 89 DA E8 ?? ?? ?? ?? 4C 89 E1 48 89 F2 E8 ?? ?? ?? ?? 48 8D \
    B5 ?? ?? 00 00 48 89 F1 48 89 DA E8 ?? ?? ?? ?? 4C 89 E1 48 89 F2 E8",
);
const SHARE_AUDIO_OBJECT: Pattern = Pattern::new(
   "48 8B 96 ?? ?? 00 00 48 8B 86 ?? ?? 00 00 0F 10 86 ?? ?? 00 00 48 8B 40 38 0F 11 44 24 20 48 \
    8D 8C 24 ?? ?? 00 00 49 89 F8 49 89 D9 FF 15 ?? ?? ?? ??",
);
const OPUS_ENCODE: Pattern = Pattern::new(
   "41 56 56 57 53 48 83 EC ?? 48 89 D7 48 89 CE 0F 28 84 24 ?? ?? 00 00 0F 11 44 24 20 48 8D 5C \
    24 ?? 48 89 D9 E8",
);
const OPUS_CHANNEL_COUNT: Pattern = Pattern::new("0F B7 41 ?? C3");
const OPUS_CTL_SET: Pattern = Pattern::new("48 89 F1 41 B8 A2 0F 00 00 E8");
const OPUS_CTL_WRAPPER: Pattern =
   Pattern::new("56 48 83 EC ?? 48 89 CE 48 8B 4A ?? 44 89 C2 45 89 C8 E8");
const OPUS_SET_RATE_FIELD: Pattern =
   Pattern::new("69 46 ?? E0 93 04 00 3B C8 0F 4F C8 89 8E ?? ?? 00 00 E9");
const OPUS_SET_CHANNEL_FIELD: Pattern = Pattern::new(
   "41 8B 00 B9 01 00 00 00 3B C1 7C ?? 3B 46 ?? 7E ?? 3D 18 FC FF FF 0F 85 ?? ?? ?? ?? 89 46 ?? \
    E9",
);

pub struct SharedAudio {
   pub call:          usize,
   pub process:       usize,
   pub encoder:       usize,
   pub vtable:        usize,
   pub opus_vtable:   usize,
   pub encode_slot:   usize,
   pub encode:        usize,
   pub control:       usize,
   pub opus_state:    usize,
   pub bitrate:       usize,
   pub channels:      usize,
   pub channel_count: usize,
}

fn shared_audio_tick(image: &Image<'_>) -> Found<(usize, usize)> {
   let call = one("shared audio tick", &image.scan(SHARE_AUDIO_TICK))? + 27;
   let (parent, parent_end) = image
      .function_bounds(call)
      .ok_or("missing shared audio tick body")?;
   let parent_code = image
      .read(parent, parent_end - parent)
      .ok_or("missing shared audio caller")?;
   let (_, process) = call_target(image, &parent_code[call - parent..], call)
      .ok_or("invalid shared audio tick call")?;
   let events = SHARE_AUDIO_EVENT_CALL.find_in(parent_code);
   if !events
      .into_iter()
      .filter_map(|at| {
         let at = at + 42;
         call_target(image, &parent_code[at..], parent + at).map(|(_, target)| target)
      })
      .any(|event| {
         shared_audio_body(image, event).is_some_and(|code| {
            SHARE_AUDIO_EVENT.find_in(code).into_iter().any(|offset| {
               disasm(&code[offset..], event + offset, 1)
                  .first()
                  .and_then(|line| line.target)
                  .and_then(|address| image.read(address, 25))
                  == Some(b"soundshare audio detected")
            })
         })
      })
   {
      return Err("shared audio tick no longer handles soundshare events".into());
   }
   Ok((call, process))
}

fn shared_audio_body<'a>(image: &'a Image<'_>, address: usize) -> Option<&'a [u8]> {
   let (start, end) = image.function_bounds(address)?;
   if start != address {
      return None;
   }
   image.read(start, end - start)
}

pub fn shared_audio(image: &Image<'_>, opus: &crate::desktop_voice::Bitrate) -> Found<SharedAudio> {
   let (call, process) = shared_audio_tick(image)?;
   let body = |addr| shared_audio_body(image, addr);
   let code = body(process).ok_or("missing shared audio encode path")?;
   let object = one("shared audio encoder", &SHARE_AUDIO_OBJECT.find_in(code))?;
   let encoder = image
      .read_u32(process + object + 3)
      .ok_or("missing shared encoder field")? as usize;
   let vtable = image
      .read_u32(process + object + 10)
      .ok_or("missing shared encoder vtable field")? as usize;
   if encoder + 8 != vtable || vtable > u16::MAX as usize {
      return Err("shared audio encoder layout changed".into());
   }
   let encode_slot = opus.opus_vtable + 0x38;
   let encode = image
      .read_usize(encode_slot)
      .ok_or("missing Opus encode method")?;
   let encode_code = body(encode).ok_or("missing Opus encode body")?;
   if OPUS_ENCODE.find_in(encode_code).first() != Some(&0) {
      return Err("Opus encode method changed".into());
   }
   let count_method = image
      .read_usize(opus.opus_vtable + 0x28)
      .ok_or("missing Opus channel count method")?;
   let count_code = image
      .read(count_method, 5)
      .ok_or("missing Opus channel count body")?;
   if OPUS_CHANNEL_COUNT.find_in(count_code) != [0] {
      return Err("Opus channel count method changed".into());
   }

   let rate_code = body(opus.opus_rate).ok_or("missing Opus bitrate request body")?;
   let ctl = one(
      "Opus bitrate request dispatch",
      &OPUS_CTL_SET.find_in(rate_code),
   )? + 9;
   let (_, control) = call_target(image, &rate_code[ctl..], opus.opus_rate + ctl)
      .ok_or("invalid Opus control call")?;
   let control_code = body(control).ok_or("missing Opus control body")?;
   if OPUS_CTL_WRAPPER.find_in(control_code).first() != Some(&0) {
      return Err("Opus control ABI changed".into());
   }
   let (_, raw) = call_target(image, &control_code[18..], control + 18)
      .ok_or("missing libopus control call")?;
   let raw_code = body(raw).ok_or("missing libopus control body")?;
   let rate = one(
      "libopus user bitrate",
      &OPUS_SET_RATE_FIELD.find_in(raw_code),
   )?;
   let channels = one(
      "libopus forced channels",
      &OPUS_SET_CHANNEL_FIELD.find_in(raw_code),
   )?;
   let bitrate = image
      .read_u32(raw + rate + 14)
      .ok_or("missing Opus bitrate field")? as usize;
   if !bitrate.is_multiple_of(4) || bitrate > u16::MAX as usize {
      return Err("Opus bitrate field changed".into());
   }
   Ok(SharedAudio {
      call,
      process,
      encoder,
      vtable,
      opus_vtable: opus.opus_vtable,
      encode_slot,
      encode,
      control,
      opus_state: usize::from(control_code[11]),
      bitrate,
      channels: usize::from(raw_code[channels + 30]),
      channel_count: usize::from(count_code[3]),
   })
}

pub const KEYFRAME_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("56 57 55 53 48 81 EC ?? ?? 00 00 44 89 CF 4C 89 C6"),
   len:     17,
};
const KEYFRAME_COMMAND: Pattern = Pattern::new(
   "48 81 C1 ?? ?? 00 00 48 8D 54 24 ?? 89 6A 08 48 B8 04 00 00 00 00 00 00 80 48 89 02 E8",
);
const ENCODER_COMMAND: Pattern = Pattern::new("48 83 39 FE 75 ?? 48 8B 49 08 E9 ?? ?? ?? ?? E9");
const ENCODER_COMMAND_TABLE: Pattern = Pattern::new(
   "48 B8 00 00 00 00 00 00 00 80 4C 8B B5 ?? ?? 00 00 49 33 06 48 83 F8 ?? 6A ?? 59 48 0F 42 C8 \
    48 8D 05 ?? ?? ?? ?? 48 63 0C 88 48 01 C1",
);
const KEYFRAME_MILLISECONDS: Pattern = Pattern::new(
   "41 8B 46 08 31 C9 85 C0 0F 95 C1 41 89 8F ?? ?? 00 00 41 89 87 ?? ?? 00 00 4C 89 F9 E8 ?? ?? \
    ?? ?? 41 83 BF ?? ?? 00 00 01 0F 85 ?? ?? ?? ?? 41 8B 87 ?? ?? 00 00 B9 E8 03 00 00 31 D2 F7 \
    F1 69 CA 40 42 0F 00",
);
const KEYFRAME_CALL: Pattern = Pattern::new(
   "41 80 BE ?? ?? 00 00 00 74 ?? 48 8B 85 ?? ?? 00 00 8B 90 ?? ?? 00 00 C6 85 ?? ?? 00 00 01 4C \
    89 F9 49 89 D8 44 8B 8D ?? ?? 00 00 E8 ?? ?? ?? ?? 90",
);

pub fn keyframe_interval(image: &Image<'_>, sender: SendQuality) -> Found<usize> {
   let command = one("keyframe interval command", &image.scan(KEYFRAME_COMMAND))?;
   let entry = image
      .function_containing(command)
      .ok_or("missing keyframe setter bounds")?;
   if !KEYFRAME_ENTRY.at(image, entry) {
      return Err("keyframe setter entry changed".into());
   }
   let (_, wrapper) = call_target(
      image,
      image.read(command + 28, 5).ok_or("missing encoder call")?,
      command + 28,
   )
   .ok_or("invalid encoder command call")?;
   if image
      .read(wrapper, 16)
      .is_none_or(|code| ENCODER_COMMAND.find_in(code) != [0])
   {
      return Err("encoder command entry changed".into());
   }
   let encoder = disasm(
      image.read(wrapper + 10, 5).ok_or("missing encoder jump")?,
      wrapper + 10,
      1,
   )
   .first()
   .and_then(|line| line.target)
   .ok_or("invalid encoder dispatch jump")?;
   let (start, end) = image
      .function_bounds(encoder)
      .ok_or("missing encoder dispatch bounds")?;
   let code = image
      .read(start, end - start)
      .ok_or("missing encoder dispatch body")?;
   let table = one(
      "encoder command jump table",
      &ENCODER_COMMAND_TABLE.find_in(code),
   )? + 31;
   let table = disasm(&code[table..], start + table, 1)
      .first()
      .and_then(|line| line.target)
      .ok_or("missing encoder jump table address")?;
   let displacement = image
      .read_u32(table + 4 * size_of::<u32>())
      .ok_or("missing keyframe command branch")?;
   let branch = table.wrapping_add_signed(displacement.cast_signed() as isize);
   let milliseconds = one(
      "encoder keyframe milliseconds",
      &KEYFRAME_MILLISECONDS.find_in(code),
   )?;
   if branch != start + milliseconds {
      return Err("encoder command no longer sets the keyframe interval".into());
   }
   let site = one("sender keyframe interval call", &image.scan(KEYFRAME_CALL))? + 43;
   let (start, end) = image
      .function_bounds(site)
      .ok_or("missing sender options caller bounds")?;
   let code = image
      .read(start, end - start)
      .ok_or("missing sender options caller body")?;
   if call_target(image, &code[site - start..], site) != Some((5, entry))
      || !disasm(code, start, code.len())
         .iter()
         .any(|line| line.text.starts_with("call ") && line.target == Some(sender.options))
   {
      return Err("keyframe and video settings no longer share a caller".into());
   }
   Ok(entry)
}

pub fn encoder_quality(image: &Image<'_>, sender: SendQuality) -> Found<EncoderQuality> {
   let (_, tick_end) = image
      .function_bounds(sender.tick)
      .ok_or("missing encoder tick bounds")?;
   let code = image
      .read(sender.tick, tick_end - sender.tick)
      .ok_or("missing encoder tick body")?;
   let site = |name, pattern: Pattern| one(name, &pattern.find_in(code)).map(|at| sender.tick + at);
   let parameters = one("encoder parameters", &image.scan(ENCODER_PARAMS))?;
   let (start, end) = image
      .function_bounds(parameters)
      .ok_or("missing encoder parameters bounds")?;
   if start != parameters {
      return Err("encoder parameters entry changed".into());
   }
   let parameters_code = image
      .read(start, end - start)
      .ok_or("missing encoder parameters body")?;
   one(
      "encoder parameter rates",
      &ENCODER_PARAMS_RATES.find_in(parameters_code),
   )?;
   let screen = image
      .read_u32(parameters + 19)
      .ok_or("missing encoder screen flag")? as usize;
   let apply = site("encoder network result", TICK_NETWORK_APPLY)?;
   let network_call = apply + 46;
   let decode = |at| {
      image
         .read(at, 5)
         .and_then(|code| call_target(image, code, at))
         .map(|(_, callee)| callee)
   };
   let network_limit = decode(network_call).ok_or("missing encoder network cap")?;
   let limit_code = image
      .read(network_limit, 34)
      .ok_or("missing encoder cap function")?;
   if screen == 0
      || !Pattern::new(
         "56 48 83 EC ?? 48 89 CA 48 8D 74 24 ?? 48 89 F1 E8 ?? ?? ?? ?? 48 8B 4E 10 31 C0 48 85 \
          C9 48 0F 4F C1",
      )
      .find_in(limit_code)
      .starts_with(&[0])
      || call_target(image, &limit_code[16..], network_limit + 16) != Some((5, sender.cap))
   {
      return Err("encoder update layout changed".into());
   }
   Ok(EncoderQuality {
      parameters,
      screen,
      network_call,
      network_limit,
   })
}

pub fn native_send(image: &Image<'_>) -> Found<SendQuality> {
   if Abi::of(image) != Abi::Win64 {
      return Err("screen-share sender is only mapped on Windows".into());
   }
   let (configure, configure_code) = sender_function(
      image,
      "sender quality update",
      SEND_QUALITY,
      SEND_QUALITY_ENTRY,
   )?;
   let (cap, cap_code) = sender_function(image, "sender bitrate cap", SEND_CAP, SEND_CAP_ENTRY)?;
   let field = |at| {
      image
         .read_u32(at)
         .filter(|&offset| (1..=i32::MAX.unsigned_abs()).contains(&offset))
         .map(|offset| offset as usize)
         .ok_or("invalid sender field")
   };
   let bounds = configure
      + one(
         "sender bitrate bounds",
         &SEND_BOUNDS.find_in(configure_code),
      )?;
   let preferred = configure + one("sender start bitrate", &SEND_TARGET.find_in(configure_code))?;
   let active = configure
      + one(
         "sender video active flag",
         &SEND_ACTIVE.find_in(configure_code),
      )?;
   let cap_override = cap
      + one(
         "sender maximum override",
         &SEND_CAP_OVERRIDE.find_in(cap_code),
      )?;
   one(
      "sender bitrate cap result",
      &SEND_CAP_RESULT.find_in(cap_code),
   )?;
   let refresh = one("sender activation call", &image.scan(SEND_RATE_REFRESH))? + 9;
   let refresh_code = image
      .read(refresh, 5)
      .ok_or("missing sender activation call")?;
   let copy = one("sender configuration copy", &image.scan(SEND_CONFIG_COPY))?;
   let options = sender_options(image, copy, configure)?;
   let (tick_call, tick, tick_code) = sender_tick(image)?;
   let tick_rates = tick
      + one(
         "sender tick rate source",
         &TICK_RATE_INPUT.find_in(tick_code),
      )?;
   let tick_fps = tick + one("sender tick FPS", &TICK_FPS.find_in(tick_code))?;
   let tick_rate_log = tick
      + one(
         "sender tick bitrate bounds",
         &TICK_RATE_LOG.find_in(tick_code),
      )?;
   let minimum = field(bounds + 17)?;
   let target = field(preferred + 3)?;
   let maximum = field(bounds + 3)?;
   let active = field(active + 2)?;
   let screen = field(configure + 48)?;
   let fps = field(tick_fps + 3)?;
   if fps.checked_add(4) != Some(minimum)
      || minimum.checked_add(4) != Some(target)
      || target.checked_add(4) != Some(maximum)
      || !minimum.is_multiple_of(4)
      || field(copy + 7)? != target
      || field(copy + 17)?.checked_add(12) != Some(minimum)
      || field(tick_rates + 3)? != field(copy + 17)?
      || field(tick_rate_log + 3)? != minimum
      || field(tick_rate_log + 10)? != maximum
      || call_target(image, refresh_code, refresh) != Some((5, configure))
      || field(cap + 62)? != active
      || field(cap + 77)? != screen
      || field(cap_override + 3)? != maximum
   {
      return Err("screen-share sender layout changed".into());
   }
   Ok(SendQuality {
      configure,
      cap,
      options,
      tick,
      tick_call,
      active,
      screen,
      fps,
      minimum,
      target,
      maximum,
   })
}

fn sender_options(image: &Image<'_>, copy: usize, configure: usize) -> Found<usize> {
   let (start, end) = image
      .function_bounds(copy)
      .ok_or("missing sender options bounds")?;
   let code = image
      .read(start, end - start)
      .ok_or("missing sender options body")?;
   let command = start
      + one(
         "sender options command",
         &SEND_OPTIONS_COMMAND.find_in(code),
      )?;
   let refresh = command + 33;
   if !SEND_OPTIONS_ENTRY.at(image, start)
      || !code
         .get(..SEND_OPTIONS_ENTRY.len)
         .is_some_and(|head| relocatable(head, start))
      || image
         .read(refresh, 5)
         .and_then(|call| call_target(image, call, refresh))
         != Some((5, configure))
   {
      return Err("screen-share sender options ABI changed".into());
   }
   Ok(start)
}

fn sender_function<'a>(
   image: &'a Image<'_>,
   name: &str,
   signature: Pattern,
   prologue: Prologue,
) -> Found<(usize, &'a [u8])> {
   let entry = one(name, &image.scan(signature))?;
   let (start, end) = image
      .function_bounds(entry)
      .ok_or("missing sender bounds")?;
   let code = image
      .read(start, end - start)
      .ok_or("missing sender function")?;
   if start != entry
      || !prologue.at(image, entry)
      || !code
         .get(..prologue.len)
         .is_some_and(|head| relocatable(head, start))
   {
      return Err(format!("{name} entry changed"));
   }
   Ok((entry, code))
}

fn sender_tick<'a>(image: &'a Image<'_>) -> Found<(usize, usize, &'a [u8])> {
   let call_site = one("screen-share sender tick call", &image.scan(SEND_TICK))? + 21;
   let call = image
      .read(call_site, 5)
      .ok_or("missing screen-share tick call")?;
   let (_, tick) = call_target(image, call, call_site).ok_or("missing screen-share tick target")?;
   let (start, end) = image
      .function_bounds(tick)
      .ok_or("missing sender tick bounds")?;
   let code = image
      .read(start, end - start)
      .ok_or("missing sender tick body")?;
   if tick != start || !SEND_TICK_ENTRY.find_in(code).starts_with(&[0]) {
      return Err("screen-share sender tick ABI changed".into());
   }
   Ok((call_site, tick, code))
}

const FRAME_DROP: Pattern = Pattern::new(
   "80 79 ?? 01 0F 85 ?? ?? ?? ?? 80 79 ?? 00 74 ?? C6 41 ?? 00 83 61 ?? 00 F3 0F 10 41 ??",
);
const FRAME_DROP_CALL: Pattern =
   Pattern::new("4C 89 E1 E8 ?? ?? ?? ?? 40 88 C7 C6 85 ?? ?? ?? ?? 01 C6 85");
const FRAME_DROP_MESSAGE: &[u8] = b"frame dropped by the frame dropper (encoder over target)";
const DROP_LOG: Pattern = Pattern::new("48 8D 15 ?? ?? ?? ?? 4C 8D 85 ?? ?? ?? ?? 49 89 10");

pub const PACER_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("41 56 56 57 53 48 83 EC ?? 48 8B 81 ?? ?? ?? ??"),
   len:     16,
};
const PACER: Pattern = Pattern::new(
   "41 56 56 57 53 48 83 EC ?? 48 8B 81 ?? ?? ?? ?? 48 89 81 ?? ?? ?? ?? 80 B9 ?? ?? ?? ?? 01 75 \
    ?? 48 89 D3 48 89 CE E8 ?? ?? ?? ?? 48 85 C0",
);
const PACER_RAISE: Pattern = Pattern::new("48 3B 86 ?? ?? ?? ?? 7E ?? 48 89 86 ?? ?? ?? ??");
const PACER_DEBT: Pattern = Pattern::new(
   "48 8B 9F ?? ?? ?? ?? 48 89 F9 E8 ?? ?? ?? ?? BA ?? ?? ?? ?? 48 89 C1 E8 ?? ?? ?? ?? 48 89 D9 \
    48 89 C2 E8 ?? ?? ?? ?? 48 89 87 ?? ?? ?? ??",
);
const PACER_MEDIA_RATE: Pattern =
   Pattern::new("48 8B 91 ?? ?? ?? ?? 48 8B 89 ?? ?? ?? ?? E9 ?? ?? ?? ??");
pub const PACER_MEDIA_RATE_HEAD: usize = 14;
const MIN_MEDIA_RATE: [u8; 11] = [
   0x48, 0x89, 0xD0, 0x48, 0x39, 0xD1, 0x48, 0x0F, 0x4C, 0xC1, 0xC3,
];
const QUEUE_TIME: Pattern = Pattern::new(
   "56 48 83 EC ?? 48 89 CE E8 ?? ?? ?? ?? 48 8B 96 ?? ?? ?? ?? 48 89 C1 48 83 C4 ?? 5E E9",
);

pub struct FrameDrop {
   pub predicate: usize,
   pub call:      usize,
}

pub fn frame_drop(image: &Image<'_>) -> Found<FrameDrop> {
   if Abi::of(image) != Abi::Win64 {
      return Err("frame dropping is only mapped on Windows".into());
   }
   let predicate = one("encoder frame-drop predicate", &image.scan(FRAME_DROP))?;
   let call = one("encoder frame-drop call", &image.scan(FRAME_DROP_CALL))? + 3;
   let (start, end) = image
      .function_bounds(call)
      .ok_or("missing encoder function bounds")?;
   let code = image
      .read(start, end - start)
      .ok_or("missing encoder function body")?;
   let named = DROP_LOG.find_in(code).into_iter().any(|at| {
      let literal = disasm(&code[at..], start + at, 1)
         .first()
         .and_then(|line| line.target);
      literal.and_then(|literal| image.read(literal, FRAME_DROP_MESSAGE.len()))
         == Some(FRAME_DROP_MESSAGE)
   });
   if !named || call_target(image, &code[call - start..], call) != Some((5, predicate)) {
      return Err("frame-drop decision changed".into());
   }
   Ok(FrameDrop { predicate, call })
}

pub struct PacerDrain {
   pub entry:      usize,
   pub base:       usize,
   pub rate:       usize,
   pub media_rate: usize,
}

pub fn pacer_drain(image: &Image<'_>) -> Found<PacerDrain> {
   if Abi::of(image) != Abi::Win64 {
      return Err("packet pacing is only mapped on Windows".into());
   }
   let entry = one("pacer drain rate update", &image.scan(PACER))?;
   let (start, end) = image
      .function_bounds(entry)
      .ok_or("missing pacer function bounds")?;
   let code = image.read(start, end - start).ok_or("missing pacer body")?;
   if start != entry
      || !code
         .get(..PACER_ENTRY.len)
         .is_some_and(|head| relocatable(head, start))
   {
      return Err("pacer entry changed".into());
   }
   let read = |at| image.read_u32(at).ok_or("missing pacer field");
   let base = read(entry + 12)?;
   let rate = read(entry + 19)?;
   let raise = entry + one("pacer queue-based rate update", &PACER_RAISE.find_in(code))?;
   let queue_bytes =
      call_target(image, &code[38..], entry + 38).ok_or("missing pacer queue size call")?;
   let readers: Vec<_> = image
      .scan(QUEUE_TIME)
      .into_iter()
      .filter(|&at| {
         image.function_containing(at) == Some(at)
            && image.read_u32(at + 16) == Some(rate)
            && image
               .read(at + 8, 5)
               .and_then(|code| call_target(image, code, at + 8))
               == Some(queue_bytes)
      })
      .collect();
   one("pacer expected queue time", &readers)?;
   if base == rate
      || !base.is_multiple_of(8)
      || !rate.is_multiple_of(8)
      || i32::try_from(base).is_err()
      || i32::try_from(rate).is_err()
      || read(raise + 3)? != base
      || read(raise + 12)? != rate
   {
      return Err("pacer queue rate fields changed".into());
   }
   let debt = one("pacer media debt update", &image.scan(PACER_DEBT))?;
   let call = debt + 10;
   let media_rate = image
      .read(call, 5)
      .and_then(|code| call_target(image, code, call))
      .map(|(_, target)| target)
      .ok_or("missing effective media rate call")?;
   let getter = image
      .read(media_rate, 19)
      .ok_or("missing effective media rate body")?;
   let ceiling = read(media_rate + 3)?;
   let tail = media_rate + PACER_MEDIA_RATE_HEAD;
   let minimum = disasm(&getter[PACER_MEDIA_RATE_HEAD..], tail, 1)
      .first()
      .and_then(|line| line.target);
   if !PACER_MEDIA_RATE.find_in(getter).starts_with(&[0])
      || read(media_rate + 10)? != rate
      || ceiling == base
      || ceiling == rate
      || !ceiling.is_multiple_of(8)
      || minimum.and_then(|at| image.read(at, MIN_MEDIA_RATE.len())) != Some(&MIN_MEDIA_RATE)
   {
      return Err("pacer media rate limit changed".into());
   }
   Ok(PacerDrain {
      entry,
      base: base as usize,
      rate: rate as usize,
      media_rate,
   })
}

pub struct VideoQuality {
   pub serialize: usize,
   /// Indices into the native seven-word `DesktopVideoQuality` value.
   pub fps:       usize,
   pub minimum:   usize,
   pub target:    usize,
   pub maximum:   usize,
}

pub fn outgoing_video(image: &Image<'_>) -> Found<VideoQuality> {
   if Abi::of(image) != Abi::Win64 {
      return Err("screen share is only mapped on Windows".to_owned());
   }
   let serialize = one(
      "desktop video quality serializer",
      &image.scan(VIDEO_QUALITY),
   )?;
   let (start, end) = image
      .function_bounds(serialize)
      .ok_or("missing video quality bounds")?;
   if start != serialize || !VIDEO_QUALITY_ENTRY.at(image, serialize) {
      return Err("video quality entry changed".into());
   }
   let code = image
      .read(start, end - start)
      .ok_or("missing video quality body")?;
   let fields = VIDEO_FIELD.find_in(code);
   let field = |name: &[u8]| {
      let matches = fields
         .iter()
         .filter_map(|&at| {
            let offset = usize::from(code[at + 3]);
            let len = usize::from(code[at + 28]);
            if !(4..=24).contains(&offset) || !offset.is_multiple_of(4) || len != name.len() {
               return None;
            }
            let literal = disasm(&code[at + 9..], start + at + 9, 1).first()?.target?;
            (image.read(literal, len)? == name).then_some(offset / 4)
         })
         .collect::<Vec<_>>();
      one("desktop video quality field", &matches)
   };
   let fps = field(b"framerate")?;
   let minimum = field(b"min_bitrate")?;
   let target = field(b"target_bitrate")?;
   let maximum = field(b"max_bitrate")?;
   if [fps, minimum, target, maximum] != [3, 4, 5, 6] {
      return Err("desktop video quality layout changed".into());
   }
   let callers = image
      .scan(QUALITY_COMMAND)
      .into_iter()
      .filter(|&addr| {
         let Some(code) = image.read(addr, 57) else {
            return false;
         };
         let Some(name) = disasm(code, addr, 1).first().and_then(|line| line.target) else {
            return false;
         };
         image.read(name, 7) == Some(b"quality")
            && call_target(image, &code[52..], addr + 52) == Some((5, serialize))
      })
      .collect::<Vec<_>>();
   one("screen-share quality command", &callers)?;
   Ok(VideoQuality {
      serialize,
      fps,
      minimum,
      target,
      maximum,
   })
}

pub struct StreamQuality {
   pub check:    usize,
   pub max_tier: u8,
}

pub fn locate(image: &Image<'_>) -> Found<StreamQuality> {
   if Abi::of(image) != Abi::Win64 {
      return Err("stream quality is only mapped on Windows".to_owned());
   }
   let check = one("stream quality predicate", &image.scan(CHECK))?;
   let max_tier = quality_table_tier(image, check)
      .ok_or_else(|| "stream quality predicate or preset table changed".to_owned())?;
   Ok(StreamQuality { check, max_tier })
}

fn quality_table_tier(image: &Image<'_>, check: usize) -> Option<u8> {
   let (start, end) = image.function_bounds(check)?;
   if start != check || !PROLOGUE.at(image, check) {
      return None;
   }
   let code = image.read(start, end.checked_sub(start)?)?;
   if CHECK_BOOST.find_in(code).is_empty() {
      return None;
   }
   let table = disasm(code, start, 11).last()?.target?;
   let loops = NEXT_QUALITY.find_in(code);
   let offset = *loops.first()?;
   let limit = usize::try_from(image.read_u32(start + offset + 7)?).ok()?;
   let size = limit.checked_sub(TIER_OFFSET)?;
   if !(ROW_SIZE..=64 * ROW_SIZE).contains(&size) || size % ROW_SIZE != 0 {
      return None;
   }
   let rows = image.read(table, size)?;
   let mut max_tier = 0;
   for row in rows.as_chunks::<ROW_SIZE>().0 {
      // The requirement marker puts the stream boost tier in the next byte.
      if row[9] == 1 {
         max_tier = max_tier.max(row[10]);
      }
   }
   (1..=3).contains(&max_tier).then_some(max_tier)
}
