//! The quality Desktop Phoenix asks its media engine to share a screen at.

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
   Prologue,
   one,
};

const VIDEO_REQUEST_ENTRY: Prologue = Prologue {
   pattern: Pattern::new("41 57 41 56 56 57 53 48 83 EC ?? 4C 89 C3 48 89 D7 48 89 CE"),
   len:     20,
};
const VIDEO_REQUEST: Pattern = Pattern::new(
   "41 57 41 56 56 57 53 48 83 EC ?? 4C 89 C3 48 89 D7 48 89 CE 41 BF 01 00 00 00 4C 8D 74 24 ?? \
    4D 89 7E 08 49 C7 46 10 07 00 00 00 41 C6 06 09",
);
/// A field's name, written before its value. The branch after it leaves on an
/// error.
const VIDEO_REQUEST_NAME: Pattern = Pattern::new(
   "48 8D 15 ?? ?? ?? ?? 41 B8 ?? 00 00 00 48 89 D9 E8 ?? ?? ?? ?? 48 85 C0",
);
const VIDEO_REQUEST_VALUE: [u8; 3] = [0x48, 0x63, 0x47];
/// The last rate goes through a helper that takes the field's address.
const VIDEO_REQUEST_LAST: Pattern =
   Pattern::new("4C 8D 47 ?? 48 8D 5C 24 ?? 48 8D 54 24 ?? 48 89 D9 E8 ?? ?? ?? ??");
const VIDEO_REQUEST_LAST_NAME: Pattern =
   Pattern::new("48 8D 15 ?? ?? ?? ?? 41 B8 0B 00 00 00 48 89 F9 E8 ?? ?? ?? ??");
const STREAM_SOURCE_OP: Pattern = Pattern::new(
   "4C 8D 05 ?? ?? ?? ?? 48 8D 5C 24 ?? 48 89 D9 E8 ?? ?? ?? ?? 48 8B 03 48 83 F8 FE 0F 85 ?? ?? \
    ?? ??",
);
const STREAM_SOURCE_QUALITY: Pattern = Pattern::new(
   "48 8D 15 ?? ?? ?? ?? 41 B8 07 00 00 00 48 89 F9 E8 ?? ?? ?? ?? 48 85 C0 0F 85 ?? ?? ?? ?? 83 \
    3B FF 74 ?? 4C 8D 74 24 ?? 4C 89 F1 48 89 DA 49 89 F8 E8 ?? ?? ?? ??",
);
const STREAM_SOURCE_QUALITY_CALL: usize = 49;

fn function_bytes<'a>(image: &'a Image<'_>, address: usize) -> Option<&'a [u8]> {
   let (start, end) = image.function_bounds(address)?;
   if start != address {
      return None;
   }
   image.read(start, end - start)
}

pub struct VideoQuality {
   pub serialize: usize,
   pub call:      usize,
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
   // Other seven-field structs open the same way.
   let matches = image
      .scan(VIDEO_REQUEST)
      .into_iter()
      .filter(|&at| VIDEO_REQUEST_ENTRY.at(image, at))
      .filter_map(|at| Some((at, video_fields(image, at)?)))
      .collect::<Vec<_>>();
   let [(serialize, fields)] = matches[..] else {
      return Err(format!(
         "desktop video quality serializer matched {} times",
         matches.len()
      ));
   };
   if fields != [3, 4, 5, 6] {
      return Err("desktop video quality layout changed".into());
   }
   let [fps, minimum, target, maximum] = fields;
   Ok(VideoQuality {
      serialize,
      call: stream_source_quality_call(image, serialize)?,
      fps,
      minimum,
      target,
      maximum,
   })
}

/// The word each rate field of the value `serialize` borrows is read from.
fn video_fields(image: &Image<'_>, serialize: usize) -> Option<[usize; 4]> {
   let code = function_bytes(image, serialize)?;
   let names = VIDEO_REQUEST_NAME.find_in(code);
   let field = |name: &[u8]| {
      let at = *names.iter().find(|&&at| {
         usize::from(code[at + 9]) == name.len() && literal(image, serialize + at, name)
      })?;
      let value = after_name(code, at + 24)?;
      let bytes = code.get(value..value + 4)?;
      let offset = usize::from(bytes[3]);
      (bytes[..3] == VIDEO_REQUEST_VALUE && offset.is_multiple_of(4)).then_some(offset / 4)
   };
   let last = VIDEO_REQUEST_LAST.find_in(code).into_iter().find(|&at| {
      let helper = call_target(image, &code[at + 17..], serialize + at + 17)
         .and_then(|(_, helper)| Some((helper, function_bytes(image, helper)?)));
      helper.is_some_and(|(helper, code)| {
         VIDEO_REQUEST_LAST_NAME
            .find_in(code)
            .into_iter()
            .any(|name| literal(image, helper + name, b"max_bitrate"))
      })
   })?;
   let maximum = usize::from(code[last + 3]);
   Some([
      field(b"framerate")?,
      field(b"min_bitrate")?,
      field(b"target_bitrate")?,
      maximum.is_multiple_of(4).then_some(maximum / 4)?,
   ])
}

/// Where a name's value is written, past the `jne` to the error exit or at the
/// target of the last field's `je`.
fn after_name(code: &[u8], at: usize) -> Option<usize> {
   match code.get(at..at + 2)? {
      [0x0F, 0x85] => Some(at + 6),
      [0x75, _] => Some(at + 2),
      &[0x74, skip] => Some(at + 2 + usize::from(skip)),
      _ => None,
   }
}

fn literal(image: &Image<'_>, at: usize, text: &[u8]) -> bool {
   image
      .read(at, 7)
      .and_then(|code| disasm(code, at, 1).first()?.target)
      .and_then(|text_at| image.read(text_at, text.len()))
      == Some(text)
}

/// The quality in `prepare_stream_source`. `set_video_quality` serializes the
/// same type for cameras too, so it keeps Discord's values.
fn stream_source_quality_call(image: &Image<'_>, serialize: usize) -> Found<usize> {
   const OPERATION: &[u8] = b"prepare_stream_source";
   let callees = |start: usize, code: &[u8]| {
      disasm(code, start, code.len())
         .into_iter()
         .filter(|line| line.text.starts_with("call "))
         .filter_map(|line| line.target)
         .collect::<Vec<_>>()
   };
   let operations = image
      .scan(STREAM_SOURCE_OP)
      .into_iter()
      .filter(|&at| {
         let name = || {
            let descriptor = disasm(image.read(at, 7)?, at, 1).first()?.target?;
            (image.read_usize(descriptor + 24)? == OPERATION.len())
               .then(|| image.read(image.read_usize(descriptor + 16)?, OPERATION.len()))?
         };
         name() == Some(OPERATION)
      })
      .collect::<Vec<_>>();
   let start = one("prepare stream source request", &operations)? + 33;
   let code = image
      .read(start, 96)
      .ok_or("missing stream source request arguments")?;
   let wrapper = *callees(start, code)
      .first()
      .ok_or("missing stream source argument serializer")?;
   let code = function_bytes(image, wrapper).ok_or("missing stream source argument body")?;
   let calls = callees(wrapper, code)
      .into_iter()
      .filter_map(|arguments| {
         let code = function_bytes(image, arguments)?;
         let [field] = STREAM_SOURCE_QUALITY.find_in(code)[..] else {
            return None;
         };
         let call = arguments + field + STREAM_SOURCE_QUALITY_CALL;
         let (5, target) = call_target(image, &code[field + STREAM_SOURCE_QUALITY_CALL..], call)?
         else {
            return None;
         };
         (target == serialize && literal(image, arguments + field, b"quality")).then_some(call)
      })
      .collect::<Vec<_>>();
   one("stream source quality field", &calls)
}
