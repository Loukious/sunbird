//! Voice settings in the Windows Desktop Phoenix client.

use phoenix_hook::{
   image::Image,
   pattern::Pattern,
   x86::{
      Abi,
      disasm,
      relocatable,
   },
};

use crate::{
   Found,
   Prologue,
   one,
};

const BITRATE_NAME: Pattern = Pattern::new("48 8D 15 ?? ?? ?? ?? 41 B8 0D 00 00 00 E8");
pub const BITRATE_REQUEST_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("41 56 56 57 53 48 81 EC ?? ?? 00 00 48 89 D7 48 89 CE"),
   len:     18,
};
const BITRATE_REQUEST: Pattern = Pattern::new(
   "41 56 56 57 53 48 81 EC ?? ?? 00 00 48 89 D7 48 89 CE 41 81 F8 ?? ?? ?? ?? BB ?? ?? ?? ?? 41 \
    0F 4D D8 F6 82 ?? ?? ?? ?? 01 41 0F 45 D8 80 BA ?? ?? ?? ?? 00 49 BE ?? ?? ?? ?? ?? ?? ?? ?? \
    41 0F 44 D8",
);
const BITRATE_REQUEST_BUILD: Pattern = Pattern::new(
   "48 8D 44 24 ?? 89 58 08 4C 89 30 48 89 44 24 20 4C 8D 05 ?? ?? ?? ?? 41 B9 0D 00 00 00 48 89 \
    F1 48 89 FA E8 ?? ?? ?? ??",
);

pub fn bitrate_request(image: &Image<'_>) -> Found<usize> {
   let (entry, code) = function(
      image,
      "voice bitrate request",
      BITRATE_REQUEST,
      BITRATE_REQUEST_ENTRY,
   )?;
   let lookup = one("voice bitrate request lookup", &BITRATE_NAME.find_in(code))?;
   let build = one(
      "voice bitrate request payload",
      &BITRATE_REQUEST_BUILD.find_in(code),
   )?;
   if !reads_literal(image, entry + lookup, b"voice_bitrate")
      || !reads_literal(image, entry + build + 16, b"voice_bitrate")
   {
      return Err("voice bitrate request field changed".into());
   }
   Ok(entry)
}

pub const FIDELITY_REQUEST_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("56 57 53 48 83 EC ?? 44 89 C7 89 D3 48 8B 31"),
   len:     15,
};
const FIDELITY_REQUEST: Pattern = Pattern::new(
   "89 58 10 89 78 14 48 8D 0D ?? ?? ?? ?? 48 89 4C 24 20 48 8D 15 ?? ?? ?? ?? 41 B8 17 00 00 00 \
    48 89 F1 49 89 C1 E8 ?? ?? ?? ??",
);
// The caps serializer writes `caps[0]` after the rate's name and `caps[1]`
// after the channel count's, the order the request stores its arguments in.
const FIDELITY_RATE: Pattern = Pattern::new(
   "48 8D 15 ?? ?? ?? ?? 41 B8 12 00 00 00 48 89 F9 E8 ?? ?? ?? ?? 48 85 C0 75 ?? 8B 03",
);
const FIDELITY_CHANNELS: Pattern = Pattern::new(
   "48 8D 15 ?? ?? ?? ?? 41 B8 11 00 00 00 48 89 F9 E8 ?? ?? ?? ?? 48 85 C0 74 ??",
);
const FIDELITY_CHANNELS_VALUE: [u8; 3] = [0x8B, 0x43, 0x04];

pub fn fidelity_request(image: &Image<'_>) -> Found<usize> {
   if Abi::of(image) != Abi::Win64 {
      return Err("voice fidelity is only mapped on Windows".into());
   }
   let sites = image
      .scan(FIDELITY_REQUEST)
      .into_iter()
      .filter(|site| reads_literal(image, site + 18, b"set_voice_fidelity_caps"))
      .collect::<Vec<_>>();
   let site = one("voice fidelity request", &sites)?;
   let entry = image
      .function_containing(site)
      .filter(|&entry| {
         FIDELITY_REQUEST_ENTRY.at(image, entry)
            && image
               .read(entry, FIDELITY_REQUEST_ENTRY.len)
               .is_some_and(|code| relocatable(code, entry))
      })
      .ok_or("voice fidelity request entry changed")?;
   let schema = image
      .scan(FIDELITY_RATE)
      .into_iter()
      .filter(|&rate| reads_literal(image, rate, b"max_sample_rate_hz"))
      .find_map(|rate| {
         let (_, end) = image.function_bounds(rate)?;
         let code = image.read(rate, end - rate)?;
         FIDELITY_CHANNELS.find_in(code).into_iter().find(|&channels| {
            let value = channels + 26 + usize::from(code[channels + 25]);
            reads_literal(image, rate + channels, b"max_channel_count")
               && code.get(value..value + 3) == Some(&FIDELITY_CHANNELS_VALUE)
         })
      });
   if schema.is_none() {
      return Err("voice fidelity request field layout changed".into());
   }
   Ok(entry)
}

fn reads_literal(image: &Image<'_>, site: usize, literal: &[u8]) -> bool {
   image
      .read(site, 7)
      .and_then(|code| disasm(code, site, 1).first()?.target)
      .and_then(|addr| image.read(addr, literal.len()))
      == Some(literal)
}

/// `(out, codecs: *const [*const u8; 4], serializer) -> out`, which writes
/// `set_codecs`. Its last reference is to `stereo_send`.
pub fn codecs_request(image: &Image<'_>) -> Found<usize> {
   const STEREO: Pattern = Pattern::new(
      "48 8D 15 ?? ?? ?? ?? 41 B8 0B 00 00 00 48 89 F9 E8 ?? ?? ?? ?? 48 85 C0 0F 85 ?? ?? ?? ?? \
       41 8A 04 24 0C 14",
   );
   const ENTRY: Pattern = Pattern::new(
      "41 57 41 56 41 55 41 54 56 57 55 53 48 83 EC ?? 4C 89 C7 48 89 CE 4C 8B 3A 4C 8B 6A 08 48 \
       8B 5A 10 4C 8B 62 18",
   );
   let sites = image
      .scan(STEREO)
      .into_iter()
      .filter(|&site| reads_literal(image, site, b"stereo_send"))
      .collect::<Vec<_>>();
   let site = one("voice codecs request", &sites)?;
   image
      .function_containing(site)
      .filter(|&entry| {
         image
            .read(entry, 37)
            .is_some_and(|code| ENTRY.find_in(code) == [0])
      })
      .ok_or_else(|| "voice codecs request entry changed".to_owned())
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
