//! Voice settings in the Windows Desktop Phoenix client.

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

pub const BITRATE_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("56 57 53 48 81 EC ?? ?? 00 00 48 89 D7 41 81 F8 ?? ?? ?? ??"),
   len:     20,
};
const BITRATE: Pattern = Pattern::new(
   "56 57 53 48 81 EC ?? ?? 00 00 48 89 D7 41 81 F8 ?? ?? ?? ?? BB ?? ?? ?? ?? 41 0F 4D D8",
);
const BITRATE_NAME: Pattern = Pattern::new("48 8D 15 ?? ?? ?? ?? 41 B8 0D 00 00 00 E8");
const OPUS_SET_BITRATE: Pattern = Pattern::new(
   "48 83 EC ?? 85 D2 74 ?? 48 89 C8 41 B9 FF FF FF 7F 44 39 CA 44 0F 42 CA 48 8D 4C 24 ?? 48 89 \
    C2 41 B8 02 00 00 00 E8 ?? ?? ?? ?? 90 48 83 C4 ?? C3",
);
const OPUS_BITRATE_REQUEST: Pattern =
   Pattern::new("48 89 F1 41 B8 A2 0F 00 00 E8 ?? ?? ?? ?? 48 89 F0 48 83 C4 ?? 5E C3");
pub const OPUS_INIT_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("55 41 57 41 56 56 57 53 48 81 EC ?? ?? 00 00"),
   len:     15,
};
const OPUS_INIT: Pattern = Pattern::new(
   "55 41 57 41 56 56 57 53 48 81 EC ?? ?? 00 00 48 8D AC 24 ?? ?? 00 00 48 C7 45 ?? FE FF FF FF \
    4D 89 CE 44 89 C7 89 D3 48 89 CE 4C 8D 7D ?? 4C 89 F9 B2 04",
);
const OPUS_INIT_BITRATE: Pattern =
   Pattern::new("6A 02 41 58 41 B9 ?? ?? 00 00 E8 ?? ?? ?? ?? 90 8B 45 ?? 83 F8 FF");
const OPUS_INIT_SUCCESS: Pattern = Pattern::new("31 C0 88 46 3B 44 88 7E 3C 88 46 3D");
const OPUS_FACTORY_CALL: Pattern =
   Pattern::new("48 89 F1 89 DA E8 ?? ?? ?? ?? 80 7E 3D 02 0F 85 ?? ?? ?? ??");
const OPUS_FACTORY_VTABLE: Pattern =
   Pattern::new("0F 11 58 30 0F 11 50 20 0F 11 48 10 0F 11 00 48 8D 15 ?? ?? ?? ?? 48 81 C4");
const OPUS_BITRATE_METHOD: usize = 8;

pub const CODECS_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("55 41 57 41 56 41 55 41 54 56 57 53 48 81 EC ?? ?? 00 00"),
   len:     19,
};
const CODECS: Pattern = Pattern::new(
   "55 41 57 41 56 41 55 41 54 56 57 53 48 81 EC ?? ?? 00 00 48 8D AC 24 ?? ?? 00 00 48 C7 85 ?? \
    ?? 00 00 FE FF FF FF 4C 89 8D ?? ?? 00 00 4C 89 85 ?? ?? 00 00 48 89 D6 48 89 8D ?? ?? 00 00 \
    4C 8B 7A 28 48 8B 7A 30",
);
const CODEC_STEREO: Pattern = Pattern::new("8A 46 ?? 88 85 ?? ?? 00 00 0F 10 45 ?? 0F 10 4D ??");
const CODEC_COMPARE: Pattern = Pattern::new("3A 46 ?? 75 ?? 4C 89 F1 48 89 F2 E8");

pub const CAPTURE_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("41 56 56 57 53 48 81 EC ?? ?? 00 00 48 89 CB"),
   len:     15,
};
const CAPTURE: Pattern = Pattern::new(
   "41 56 56 57 53 48 81 EC ?? ?? 00 00 48 89 CB 48 83 BA ?? ?? 00 00 FE 75 ?? C7 03 02 00 00 00",
);
const CAPTURE_COPY: Pattern =
   Pattern::new("48 8D B2 ?? ?? 00 00 48 8D 7C 24 ?? B9 00 01 00 00 F3 A4");
const CAPTURE_RETURN: Pattern =
   Pattern::new("48 8D 74 24 ?? B9 00 01 00 00 48 89 DF F3 A4 48 89 D8");
const CAPS_WRITE: Pattern = Pattern::new(
   "41 8B 43 08 41 8B 53 0C 89 85 ?? ?? 00 00 89 95 ?? ?? 00 00 49 83 BE ?? ?? 00 00 FE",
);
const CAPS_STORE: Pattern = Pattern::new("89 81 ?? ?? 00 00 89 91 ?? ?? 00 00 48 8B 05");
const CAPS_CONSUMER: Pattern =
   Pattern::new("48 89 C8 8B 4A ?? 8B 52 ?? 85 C9 74 ?? 81 F9 81 3E 00 00 72 ?? 81 F9 01 7D 00 00");

const FILTER_NAME: Pattern = Pattern::new("48 8D 05 ?? ?? ?? ?? BA 10 00 00 00 C3");
const MIC_PROCESS_CALL: Pattern = Pattern::new(
   "48 8D B4 24 ?? ?? 00 00 48 89 F1 4C 89 EA 49 89 E8 49 89 F9 E8 ?? ?? ?? ?? 83 3E 02 75 ??",
);
const MIC_PROCESS_BLOCK: Pattern = Pattern::new(
   "49 8B 40 ?? 41 8A 48 ?? 8A 92 ?? ?? 00 00 38 D1 41 0F 94 C1 4C 8B 87 ?? ?? 00 00 4C 39 C0 41 \
    0F 94 C2 45 84 D1 0F 84 ?? ?? ?? ?? 48 89 D9 E8 ?? ?? ?? ??",
);
const MIC_CONVERT_CALL: Pattern =
   Pattern::new("48 89 E9 4C 89 F2 49 89 D8 4D 89 F9 E8 ?? ?? ?? ?? 31 F6");
const MIC_CONVERT_BLOCK: Pattern = Pattern::new(
   "48 8B 51 ?? 48 89 54 24 ?? 48 89 51 ?? 48 89 4C 24 ?? C6 41 ?? 00 0F B7 C0 48 89 44 24 ??",
);
const MIC_CONVERT_CHANNEL: Pattern =
   Pattern::new("48 8B 4C 24 ?? 31 D2 E8 ?? ?? ?? ?? 48 89 C7 49 89 D7 49 C1 E7 02");
const PLANAR_CHANNEL: Pattern = Pattern::new(
   "49 89 D1 0F B6 41 ?? 69 C0 80 3E 00 00 05 80 3E 00 00 66 41 B8 64 00 31 D2 66 41 F7 F0 44 0F \
    B7 C0 48 8B 41 ?? 48 8B 51 ?? 48 89 C1 E9 ?? ?? ?? ??",
);
const PLANAR_SLICE: Pattern = Pattern::new(
   "4C 89 C8 49 89 D1 49 F7 E0 71 ?? 31 C9 EB ?? 4A 8D 14 00 45 31 D2 4C 39 CA 48 8D 0C 81",
);
pub const MONO_DOWNMIX_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("55 41 57 41 56 41 55 41 54 56 57 53 48 81 EC ?? ?? 00 00"),
   len:     19,
};
const MONO_FORMAT: Pattern = Pattern::new(
   "45 0A 85 ?? ?? 00 00 49 83 FC 02 0F 93 C0 45 31 FF 4D 85 E4 41 0F 95 C7 45 89 C1 41 80 F1 01 \
    41 20 C1 41 F6 C0 01 4D 0F 45 FC 45 88 8D ?? ?? 00 00",
);
const MONO_CHANNEL_LIMIT: Pattern =
   Pattern::new("80 BB ?? ?? 00 00 00 74 08 48 C7 47 ?? 01 00 00 00 80 BB ?? ?? 00 00 00");
// Both high_pass_filter vtables use the same in-place processing method.
const FILTER_PROCESS_SLOT: usize = 6 * size_of::<u64>();
pub const FILTER_NODE_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("41 57 41 56 41 55 41 54 56 57 55 53 48 83 EC ??"),
   len:     16,
};
const FILTER_NODE: Pattern = Pattern::new(
   "41 57 41 56 41 55 41 54 56 57 55 53 48 83 EC ?? 48 89 D6 48 8B 79 08 4C 8B 69 10 48 8B 42 ?? \
    4C 39 E8 4C 0F 42 E8 8A 59 ?? 80 F3 01 22 5A ??",
);
pub const FILTER_CAPTURE_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("41 57 41 56 41 55 41 54 56 57 53 48 83 EC ??"),
   len:     15,
};
const FILTER_CAPTURE: Pattern = Pattern::new(
   "41 57 41 56 41 55 41 54 56 57 53 48 83 EC ?? 48 89 D6 48 8B 79 08 4C 8B 61 10 48 8B 42 ?? 4C \
    39 E0 4C 0F 42 E0 31 DB",
);
const FILTER_CAPTURE_CALL: Pattern = Pattern::new(
   "48 83 BB ?? ?? ?? ?? FF 41 0F 28 C0 0F 84 ?? ?? ?? ?? 48 8D 8B ?? ?? ?? ?? 48 89 FA E8 ?? ?? \
    ?? ?? 90 80 BB ?? ?? ?? ?? 00",
);
const FILTER_STEREO_CALL: Pattern =
   Pattern::new("0F 11 44 24 20 48 89 F9 4C 89 ?? E8 ?? ?? ?? ?? EB ??");
const FILTER_APM_CALL: Pattern = Pattern::new(
   "41 B8 A0 00 00 00 48 89 F9 48 89 F2 E8 ?? ?? ?? ?? 48 83 C7 20 48 81 C6 80 02 00 00",
);

pub struct HighPass {
   pub node:     usize,
   pub capture:  usize,
   pub apm_call: usize,
   pub mono:     usize,
}

pub struct MicrophoneGain {
   pub site:     usize,
   pub process:  usize,
   pub channels: usize,
   pub rate:     usize,
   pub samples:  usize,
   pub len:      usize,
}

pub fn microphone_gain(image: &Image<'_>) -> Found<MicrophoneGain> {
   if Abi::of(image) != Abi::Win64 {
      return Err("microphone gain is only mapped on Windows".into());
   }
   let target = |site| {
      let code = image.read(site, 5).ok_or("missing microphone call")?;
      call_target(image, code, site)
         .map(|(_, callee)| callee)
         .ok_or("invalid microphone call")
   };
   let body = |addr| {
      let (start, end) = image
         .function_bounds(addr)
         .ok_or("missing microphone function bounds")?;
      image
         .read(start, end - start)
         .map(|code| (start, code))
         .ok_or("missing microphone function body")
   };
   let site = one(
      "microphone capture processing call",
      &image.scan(MIC_PROCESS_CALL),
   )? + 20;
   let process = target(site)?;
   let (start, code) = body(process)?;
   let block = one(
      "microphone processing PCM argument",
      &MIC_PROCESS_BLOCK.find_in(code),
   )?;
   if start != process {
      return Err("invalid microphone processing entry".into());
   }
   let (caller, code) = body(site)?;
   let convert = target(
      caller
         + one(
            "microphone PCM conversion call",
            &MIC_CONVERT_CALL.find_in(code),
         )?
         + 12,
   )?;
   let (start, code) = body(convert)?;
   let layout = one(
      "microphone PCM conversion layout",
      &MIC_CONVERT_BLOCK.find_in(code),
   )?;
   let channels = usize::from(code[layout + 12]);
   let accessor = target(
      start
         + one(
            "microphone PCM channel accessor",
            &MIC_CONVERT_CHANNEL.find_in(code),
         )?
         + 7,
   )?;
   let fields = image
      .read(accessor, 49)
      .ok_or("missing planar channel accessor")?;
   if PLANAR_CHANNEL.find_in(fields) != [0] {
      return Err("planar PCM accessor changed".into());
   }
   let slice = disasm(&fields[44..], accessor + 44, 1)
      .first()
      .and_then(|line| line.target)
      .and_then(|addr| image.read(addr, 29))
      .ok_or("missing planar PCM slice routine")?;
   if PLANAR_SLICE.find_in(slice) != [0] {
      return Err("planar PCM slice layout changed".into());
   }
   let rate = usize::from(fields[6]);
   let samples = usize::from(fields[36]);
   let len = usize::from(fields[40]);
   if len != samples + size_of::<u64>()
      || len >= rate
      || rate >= channels
      || channels >= 0x80
      || image.read(process + block + 7, 1) != Some(&fields[6..7])
      || image.read(process + block + 3, 1) != Some(&code[layout + 3..layout + 4])
   {
      return Err("planar PCM field offsets changed".into());
   }
   Ok(MicrophoneGain {
      site,
      process,
      channels,
      rate,
      samples,
      len,
   })
}

pub struct MonoDownmix {
   pub entry:        usize,
   pub multichannel: usize,
}

pub fn mono_downmix(image: &Image<'_>) -> Found<MonoDownmix> {
   let selector = one("mono downmix format selector", &image.scan(MONO_FORMAT))?;
   let (entry, _) = image
      .function_bounds(selector)
      .ok_or("missing downmix initializer bounds")?;
   let head = MONO_DOWNMIX_ENTRY;
   if Abi::of(image) != Abi::Win64
      || !head.at(image, entry)
      || !image
         .read(entry, head.len)
         .is_some_and(|code| relocatable(code, entry))
   {
      return Err("mono downmix initializer entry changed".into());
   }
   let reader = one(
      "mono downmix channel limit",
      &image.scan(MONO_CHANNEL_LIMIT),
   )?;
   let limit = image
      .read_u32(reader + 2)
      .ok_or("missing downmix channel flag")?;
   let writer = image
      .read_u32(selector + 45)
      .ok_or("missing downmix flag store")?;
   let multichannel = image
      .read_u32(selector + 3)
      .ok_or("missing multichannel flag")?;
   if limit != writer || limit.checked_sub(multichannel) != Some(3) {
      return Err("mono downmix format flags changed".into());
   }
   Ok(MonoDownmix {
      entry,
      multichannel: multichannel as usize,
   })
}

pub fn high_pass(image: &Image<'_>) -> Found<HighPass> {
   let (node, node_code) = function(image, "high-pass node", FILTER_NODE, FILTER_NODE_ENTRY)?;
   let (capture, capture_code) = function(
      image,
      "capture high-pass filter",
      FILTER_CAPTURE,
      FILTER_CAPTURE_ENTRY,
   )?;
   let mut slots = image
      .scan(FILTER_NAME)
      .into_iter()
      .filter(|&entry| {
         image.read(entry, 13).is_some_and(|code| {
            disasm(code, entry, 1)
               .first()
               .and_then(|line| line.target)
               .and_then(|name| image.read(name, 16))
               == Some(b"high_pass_filter")
         })
      })
      .flat_map(|entry| image.pointers_to(entry))
      .filter(|&slot| image.read_usize(slot + FILTER_PROCESS_SLOT) == Some(node));
   if slots.next().is_none() {
      return Err("high-pass node is missing from its named vtable".into());
   }
   let verify_call = |site| {
      let code = image.read(site, 5).ok_or("missing high-pass call")?;
      let (_, target) = call_target(image, code, site).ok_or("invalid high-pass call")?;
      (image.function_containing(target) == Some(target))
         .then_some(target)
         .ok_or("missing high-pass callee bounds")
   };
   let capture_guard = one("capture high-pass call", &image.scan(FILTER_CAPTURE_CALL))?;
   let apm_call = one("APM high-pass call", &image.scan(FILTER_APM_CALL))? + 12;
   let mono = verify_call(apm_call)?;
   let stereo_node = node
      + one(
         "high-pass node stereo kernel",
         &FILTER_STEREO_CALL.find_in(node_code),
      )?
      + 11;
   let stereo_capture = capture
      + one(
         "capture high-pass stereo kernel",
         &FILTER_STEREO_CALL.find_in(capture_code),
      )?
      + 11;
   let uses_mono = |code: &[u8], start| {
      disasm(code, start, code.len())
         .iter()
         .filter(|line| line.text.starts_with("call ") && line.target == Some(mono))
         .count()
         == 2
   };
   if verify_call(capture_guard + 28)? != capture
      || image.read_u32(capture_guard + 3) != image.read_u32(capture_guard + 21)
      || verify_call(stereo_node)? != verify_call(stereo_capture)?
      || !uses_mono(node_code, node)
      || !uses_mono(capture_code, capture)
   {
      return Err("high-pass processing paths changed".into());
   }
   Ok(HighPass {
      node,
      capture,
      apm_call,
      mono,
   })
}

pub struct Codecs {
   pub entry:  usize,
   pub stereo: usize,
}

pub struct Capture {
   pub entry:       usize,
   pub sample_rate: usize,
   pub channels:    usize,
}

pub struct Bitrate {
   pub entry:       usize,
   pub opus_slot:   usize,
   pub opus_setter: usize,
   pub opus_init:   usize,
   pub opus_vtable: usize,
   pub opus_rate:   usize,
}

pub fn bitrate(image: &Image<'_>) -> Found<Bitrate> {
   let (entry, code) = function(image, "voice bitrate", BITRATE, BITRATE_ENTRY)?;
   let name = one("voice bitrate name load", &BITRATE_NAME.find_in(code))?;
   let target = disasm(&code[name..], entry + name, 1)
      .first()
      .and_then(|line| line.target);
   if target.and_then(|addr| image.read(addr, 13)) != Some(b"voice_bitrate") {
      return Err("voice bitrate field changed".into());
   }
   let opus_setter = one("Opus bitrate setter", &image.scan(OPUS_SET_BITRATE))?;
   let (start, end) = image
      .function_bounds(opus_setter)
      .ok_or("missing Opus setter bounds")?;
   let code = image
      .read(start, end - start)
      .ok_or("missing Opus setter body")?;
   let wrapper = disasm(code, start, 14)
      .into_iter()
      .find(|line| line.text.starts_with("call "))
      .and_then(|line| line.target)
      .ok_or("Opus setter no longer calls its wrapper")?;
   let request = one(
      "OPUS_SET_BITRATE request",
      &image.scan(OPUS_BITRATE_REQUEST),
   )?;
   if start != opus_setter || image.function_containing(request) != Some(wrapper) {
      return Err("Opus setter no longer issues OPUS_SET_BITRATE".into());
   }
   let opus_slot = one("Opus bitrate vtable slot", &image.pointers_to(opus_setter))?;
   let (opus_init, code) = function(image, "Opus encoder creation", OPUS_INIT, OPUS_INIT_ENTRY)?;
   let init = one("initial Opus bitrate", &OPUS_INIT_BITRATE.find_in(code))? + 10;
   if disasm(&code[init..], opus_init + init, 1)
      .first()
      .and_then(|line| line.target)
      != Some(wrapper)
   {
      return Err("Opus creation no longer sets the initial bitrate".into());
   }
   one(
      "successful Opus encoder result",
      &OPUS_INIT_SUCCESS.find_in(code),
   )?;
   let site = one("Opus factory call", &image.scan(OPUS_FACTORY_CALL))? + 5;
   let (start, end) = image
      .function_bounds(site)
      .ok_or("missing Opus factory bounds")?;
   let code = image
      .read(start, end - start)
      .ok_or("missing Opus factory body")?;
   let vtable_load = one(
      "Opus factory vtable load",
      &OPUS_FACTORY_VTABLE.find_in(code),
   )? + 15;
   let vtable = disasm(&code[vtable_load..], start + vtable_load, 1)
      .first()
      .and_then(|line| line.target)
      .ok_or("missing Opus factory vtable")?;
   if call_target(image, &code[site - start..], site) != Some((5, opus_init))
      || opus_slot.checked_sub(vtable) != Some(OPUS_BITRATE_METHOD * size_of::<u64>())
   {
      return Err("Opus bitrate slot is outside the encoder's expected vtable layout".into());
   }
   Ok(Bitrate {
      entry,
      opus_slot,
      opus_setter,
      opus_init,
      opus_vtable: vtable,
      opus_rate: wrapper,
   })
}

pub fn codecs(image: &Image<'_>) -> Found<Codecs> {
   let (entry, code) = function(image, "voice codecs", CODECS, CODECS_ENTRY)?;
   let load = one("stereo codec field load", &CODEC_STEREO.find_in(code))?;
   let compare = one(
      "stereo codec field comparison",
      &CODEC_COMPARE.find_in(code),
   )?;
   let stereo = code[load + 2];
   if stereo != code[compare + 2] || stereo & 0x80 != 0 {
      return Err("stereo codec flag changed".into());
   }
   Ok(Codecs {
      entry,
      stereo: usize::from(stereo),
   })
}

pub fn capture(image: &Image<'_>) -> Found<Capture> {
   let (entry, code) = function(image, "voice capture configuration", CAPTURE, CAPTURE_ENTRY)?;
   let source = one("capture config copy", &CAPTURE_COPY.find_in(code))?;
   let output = one("capture config return copy", &CAPTURE_RETURN.find_in(code))?;
   if code[source + 11] != code[output + 4] {
      return Err("capture return uses a different buffer".into());
   }
   let caps = one("voice fidelity command", &image.scan(CAPS_WRITE))?;
   let (_, end) = image
      .function_bounds(caps)
      .ok_or("voice fidelity command has no function")?;
   let command = image
      .read(caps, end - caps)
      .ok_or("missing voice fidelity command")?;
   let store = one(
      "voice fidelity caps store",
      &CAPS_STORE.find_in(&command[..command.len().min(100)]),
   )?;
   let source = image
      .read_u32(entry + source + 3)
      .ok_or("missing capture config offset")?;
   let copied_field = |at| {
      let offset = image.read_u32(at)?.checked_sub(source)? as usize;
      (offset >= 4 && offset + 4 <= 0x100 && offset.is_multiple_of(4)).then_some(offset)
   };
   let sample_rate = copied_field(caps + store + 2).ok_or("sample rate outside capture config")?;
   let channels = copied_field(caps + store + 8).ok_or("channel count outside capture config")?;
   let consumer = one("capture format cap consumer", &image.scan(CAPS_CONSUMER))?;
   let offsets = image
      .read(consumer, 9)
      .ok_or("missing capture cap consumer")?;
   if channels != sample_rate + 4
      || sample_rate != usize::from(offsets[5])
      || channels != usize::from(offsets[8])
   {
      return Err("voice fidelity field layout changed".into());
   }
   Ok(Capture {
      entry,
      sample_rate,
      channels,
   })
}

fn function<'a>(
   image: &'a Image<'_>,
   name: &str,
   signature: Pattern,
   prologue: Prologue,
) -> Found<(usize, &'a [u8])> {
   if Abi::of(image) != Abi::Win64 {
      return Err("voice quality is only mapped on Windows".into());
   }
   let address = one(name, &image.scan(signature))?;
   let (start, end) = image
      .function_bounds(address)
      .ok_or("missing function bounds")?;
   let code = image
      .read(start, end - start)
      .ok_or("missing function body")?;
   if start != address
      || !prologue.at(image, start)
      || !code
         .get(..prologue.len)
         .is_some_and(|head| relocatable(head, start))
   {
      return Err(format!("{name} entry changed"));
   }
   Ok((start, code))
}
