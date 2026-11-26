//! Desktop Phoenix's supported screen-share quality presets.

use phoenix_hook::{
   image::Image,
   pattern::Pattern,
   x86::{
      Abi,
      disasm,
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
   "56 57 55 53 44 8B 54 24 50 44 8B 5C 24 48 0F B6 59 ?? F6 41 ?? 01 0F 84 ?? ?? ?? ?? B9 0C 00 00 00 48 8D 35 ?? ?? ?? ??",
);

// Each accepted resolution/FPS/mode tuple occupies 16 bytes. The loop starts
// at the tier member (+12) and advances by one row until its end sentinel.
const NEXT_QUALITY: Pattern = Pattern::new("48 83 C1 10 48 81 F9 ?? ?? ?? ??");
const CHECK_BOOST: Pattern = Pattern::new("40 80 FD 01 75 ?? 84 D2 74 ?? 44 3A 44 31 FE 72 ??");
const TIER_OFFSET: usize = 12;
const ROW_SIZE: usize = 16;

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
