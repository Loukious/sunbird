//! Local appearance data in Windows Desktop Phoenix.

use phoenix_hook::{
   image::Image,
   pattern::Pattern,
   x86::{
      Abi,
      call_target,
      disasm,
      jump_target,
   },
};

use crate::{
   Found,
   Prologue,
   one,
};

pub const THEME_PROLOGUE: Prologue = Prologue {
   pattern: Pattern::new("55 41 57 41 56 41 54 56 57 53 48 81 EC ?? ?? ?? ??"),
   len:     17,
};
pub const CLEAR_THEME_PROLOGUE: Prologue = Prologue {
   pattern: Pattern::new("55 41 56 56 57 53 48 81 EC ?? ?? ?? ?? 48 8D AC 24 ?? ?? ?? ??"),
   len:     21,
};
pub const ICON_COMMIT_PROLOGUE: Prologue = Prologue {
   pattern: Pattern::new("56 57 53 48 83 EC ?? 4C 89 C6 48 89 D7 48 89 CB"),
   len:     16,
};
pub const BUILD_PALETTE_PROLOGUE: Prologue = Prologue {
   pattern: Pattern::new("55 41 57 41 56 41 55 41 54 56 57 53 48 81 EC ?? ?? ?? ??"),
   len:     19,
};
pub const SET_BASE_THEME_PROLOGUE_LEN: usize = 16;

pub const GRADIENT_SIZE: usize = 0x68;
pub const GRADIENT_NUMBER: usize = 0x20;
pub const GRADIENT_TAG: usize = 0x60;
pub const THEME_STATE_SIZE: usize = 0xC0;
pub const THEME_STATE_GRADIENT: usize = 0x40;
pub const THEME_STATE_BASE: usize = 0xB8;
pub const ICON_ROW_WORDS: usize = 5;

pub struct Theme {
   pub resolve:          usize,
   pub clear:            usize,
   pub commit_local:     usize,
   pub commit_prologue:  Prologue,
   pub build_palette:    usize,
   pub publish_window:   Option<usize>,
   pub apply_gradient:   usize,
   pub set_base:         usize,
   pub publish:          usize,
   pub publish_prologue: Prologue,
   pub gradients:        Vec<Gradient>,
}

pub struct Gradient {
   pub id:     String,
   pub label:  String,
   pub data:   [u8; GRADIENT_SIZE],
   pub base:   u8,
   pub number: u32,
}

pub fn themes(image: &Image<'_>) -> Found<Theme> {
   const OUTPUT: Pattern =
      Pattern::new("44 88 63 68 6A 60 59 48 8D 75 ?? 48 89 DF F3 A4 44 88 73 60");
   const BUILD: Pattern = Pattern::new(
      "44 89 E1 E8 ?? ?? ?? ?? 49 89 D1 48 8D 75 ?? 48 89 F1 4C 89 F2 49 89 C0 E8 ?? ?? ?? ?? 44 \
       8A 76 60 41 80 FE 02",
   );
   const LOOKUP_CALL: Pattern =
      Pattern::new("48 C1 EE 20 89 F1 E8 ?? ?? ?? ?? 48 85 C0 74 ?? 6A 68 59");
   windows(image)?;
   let site = one("appearance gradient result", &image.scan(OUTPUT))?;
   let resolve = image
      .function_containing(site)
      .filter(|&at| THEME_PROLOGUE.at(image, at))
      .ok_or_else(|| "appearance resolver prologue changed".to_owned())?;
   let (_, end) = image
      .function_bounds(resolve)
      .ok_or_else(|| "appearance resolver has no bounds".to_owned())?;
   let code = image
      .read(resolve, end - resolve)
      .ok_or_else(|| "appearance resolver is not mapped".to_owned())?;
   if BUILD.find_in(code).len() != 1 {
      return Err("appearance gradient layout changed".to_owned());
   }
   let offset = one("appearance preset lookup call", &LOOKUP_CALL.find_in(code))? + 6;
   let lookup = disasm(&code[offset..], resolve + offset, 1)
      .first()
      .and_then(|call| call.target)
      .ok_or_else(|| "appearance preset lookup has no call target".to_owned())?;
   let gradients = gradient_table(image, lookup)
      .ok_or_else(|| "appearance gradient table changed".to_owned())?;
   let (build_palette, publish, publish_prologue) = theme_updates(image)?;
   let (apply_gradient, publish_window) = gradient_application(image, build_palette, publish)?;
   let set_base = base_theme_setter(image, build_palette, publish, publish_window)?;
   let presets = one(
      "native theme selection",
      &image.scan(Pattern::new(
         "41 89 F8 4D 89 E1 E8 ?? ?? ?? ?? 45 84 F6 74 ??",
      )),
   )?;
   let select = image
      .function_containing(presets)
      .filter(|&at| THEME_PROLOGUE.at(image, at))
      .ok_or_else(|| "native theme selection prologue changed".to_owned())?;
   let clear = one(
      "native base theme selection",
      &image.scan(Pattern::new(
         "55 41 56 56 57 53 48 81 EC ?? ?? ?? ?? 48 8D AC 24 ?? ?? ?? ?? 48 C7 45 ?? FE FF FF FF \
          4C 89 CE 4C 89 C3 49 89 D6 48 89 CF E8 ?? ?? ?? ?? 4D 85 F6",
      )),
   )?;
   let (commit_local, commit_prologue) = local_theme_commit(image, select, lookup)?;
   Ok(Theme {
      resolve,
      clear,
      commit_local,
      commit_prologue,
      build_palette,
      publish_window,
      apply_gradient,
      set_base,
      publish,
      publish_prologue,
      gradients,
   })
}

fn local_theme_commit(image: &Image<'_>, select: usize, lookup: usize) -> Found<(usize, Prologue)> {
   const LOCAL: Pattern =
      Pattern::new("48 89 F1 E8 ?? ?? ?? ?? 49 89 D0 89 F9 48 89 C2 49 89 D9 E8 ?? ?? ?? ?? E9");
   const APPLY: Pattern = Pattern::new(
      "E8 ?? ?? ?? ?? 48 85 C0 74 ?? 48 8D 7C 24 ?? B9 68 00 00 00 48 89 C6 F3 A4 EB ?? C6 84 24 \
       ?? ?? ?? ?? 02 48 8D 4C 24 ?? 4C 89 FA 4D 89 F0 49 89 D9 E8 ?? ?? ?? ??",
   );
   const ENTRIES: [Prologue; 2] = [
      Prologue {
         pattern: Pattern::new("41 57 41 56 41 54 56 57 53 48 83 EC ?? 4C 89 CB"),
         len:     16,
      },
      Prologue {
         pattern: Pattern::new("41 57 41 56 41 54 56 57 55 53 48 83 EC ?? 4C 89 CB"),
         len:     17,
      },
   ];
   const COPY: Pattern = Pattern::new("B9 68 00 00 00 48 89 C7 4C 89 E6 F3 A4 C6 40 68 01");
   let select_code = function_bytes(image, select)
      .ok_or_else(|| "native theme selection is not mapped".to_owned())?;
   let local = select
      + one(
         "native local gradient application",
         &LOCAL.find_in(select_code),
      )?;
   let apply = direct_call(image, local + 19)
      .filter(|&at| image.is_function(at))
      .ok_or_else(|| "native local theme application changed".to_owned())?;
   let apply_code = function_bytes(image, apply)
      .ok_or_else(|| "native local theme application is not mapped".to_owned())?;
   let bridge = apply + one("native local gradient copy", &APPLY.find_in(apply_code))?;
   if direct_call(image, bridge) != Some(lookup) {
      return Err("native local theme lookup changed".to_owned());
   }
   let commit = direct_call(image, bridge + 49)
      .filter(|&at| function_bytes(image, at).is_some_and(|code| COPY.find_in(code).len() == 1))
      .ok_or_else(|| "native local theme commit changed".to_owned())?;
   let entry = ENTRIES
      .into_iter()
      .find(|entry| entry.at(image, commit))
      .ok_or_else(|| "native local theme commit prologue changed".to_owned())?;
   Ok((commit, entry))
}

fn function_bytes<'a>(image: &'a Image<'_>, at: usize) -> Option<&'a [u8]> {
   let (start, end) = image.function_bounds(at)?;
   if start != at {
      return None;
   }
   image.read(start, end - start)
}

fn direct_call(image: &Image<'_>, at: usize) -> Option<usize> {
   call_target(image, image.read(at, 5)?, at)
      .filter(|&(size, _)| size == 5)
      .map(|(_, target)| target)
}

fn calls_palette(image: &Image<'_>, caller: usize, code: &[u8], builder: usize) -> bool {
   const LEA_SHORT: Pattern = Pattern::new("48 8D 4D ?? 48 8D 95 ?? ?? ?? ?? E8 ?? ?? ?? ?? 90");
   const FRAME: Pattern = Pattern::new("48 89 E9 48 8D 95 ?? ?? ?? ?? E8 ?? ?? ?? ?? 90");
   [(LEA_SHORT, 11), (FRAME, 10)]
      .into_iter()
      .any(|(pattern, call)| {
         pattern
            .find_in(code)
            .into_iter()
            .any(|offset| direct_call(image, caller + offset + call) == Some(builder))
      })
}

fn publishes_global(image: &Image<'_>, caller: usize, code: &[u8], publish: usize) -> bool {
   const STATE_COPY: Pattern = Pattern::new("41 B8 C0 00 00 00 48 89 F9 E8 ?? ?? ?? ??");
   const PUBLISH: Pattern = Pattern::new("48 89 F1 48 89 FA E8 ?? ?? ?? ?? 90 C6 85");
   PUBLISH.find_in(code).into_iter().any(|offset| {
      direct_call(image, caller + offset + 6) == Some(publish)
         && !STATE_COPY.find_in(&code[..offset]).is_empty()
   })
}

fn theme_updates(image: &Image<'_>) -> Found<(usize, usize, Prologue)> {
   const PALETTE: Pattern = Pattern::new("80 BF A0 00 00 00 02 48 8D 47 40 4C 0F 45 C0");
   const PUBLISH_CALL: Pattern = Pattern::new(
      "48 89 F1 48 89 FA E8 ?? ?? ?? ?? 90 C6 85 ?? ?? ?? ?? 00 48 89 F1 E8 ?? ?? ?? ?? 90",
   );
   const PUBLISHERS: [(Prologue, Pattern); 2] = [
      (
         Prologue {
            pattern: Pattern::new("55 56 57 53 48 81 EC ?? ?? ?? ?? 48 8D AC 24 ?? ?? ?? ??"),
            len:     19,
         },
         Pattern::new("41 B8 C0 00 00 00 48 8B 5D ?? 48 89 DA E8 ?? ?? ?? ??"),
      ),
      (
         Prologue {
            pattern: Pattern::new("55 56 57 48 81 EC ?? ?? ?? ?? 48 8D AC 24 ?? ?? ?? ??"),
            len:     18,
         },
         Pattern::new("41 B8 C0 00 00 00 48 89 C1 48 8B 55 ?? E8 ?? ?? ?? ??"),
      ),
   ];
   const BASE: Pattern = Pattern::new("0F B6 ?? B8 00 00 00");
   let palette_site = one("local palette gradient field", &image.scan(PALETTE))?;
   let build_palette = image
      .function_containing(palette_site)
      .filter(|&at| BUILD_PALETTE_PROLOGUE.at(image, at))
      .ok_or_else(|| "local palette builder changed".to_owned())?;

   // Native updates build a palette, publish a 0xC0-byte state and then refresh
   // the app's theme consumers. Require the same publisher across the updates.
   let mut publish = None;
   for site in image.scan(PUBLISH_CALL) {
      let (caller, end) = image
         .function_bounds(site)
         .ok_or_else(|| "local theme update has no bounds".to_owned())?;
      let Some(code) = image.read(caller, end - caller) else {
         continue;
      };
      if !calls_palette(image, caller, code, build_palette) || BASE.find_in(code).is_empty() {
         continue;
      }
      let target = direct_call(image, site + 6)
         .ok_or_else(|| "local theme publisher call changed".to_owned())?;
      if publish.is_some_and(|address| address != target) {
         return Err("local theme publisher is ambiguous".to_owned());
      }
      publish = Some(target);
   }
   let publish = publish.ok_or_else(|| "local theme publisher changed".to_owned())?;
   let code = function_bytes(image, publish)
      .ok_or_else(|| "local theme publisher has no bounds".to_owned())?;
   let (prologue, _) = PUBLISHERS
      .into_iter()
      .find(|(entry, copy)| entry.at(image, publish) && copy.find_in(code).len() == 1)
      .ok_or_else(|| "local theme publisher layout changed".to_owned())?;
   Ok((build_palette, publish, prologue))
}

fn gradient_application(
   image: &Image<'_>,
   build_palette: usize,
   publish: usize,
) -> Found<(usize, Option<usize>)> {
   const APPLY: Pattern = Pattern::new("48 89 F9 48 89 F2 48 83 C4 ?? 5F 5E E9 ?? ?? ?? ??");
   const COMPARE: Pattern = Pattern::new(
      "8A 88 A0 00 00 00 8A 57 60 80 F9 02 74 ?? 80 FA 02 74 ?? 38 D1 75 ?? 8B 4F 20 39 48 60",
   );
   const SWAP: Pattern = Pattern::new("48 89 C8 48 89 D1 48 89 C2 E9 ?? ?? ?? ??");
   const WINDOW_PUBLISH: Pattern = Pattern::new(
      "48 8D 7D ?? 48 8D 95 ?? ?? ?? ?? 41 B8 C0 00 00 00 48 89 F9 E8 ?? ?? ?? ?? C6 85 ?? ?? ?? \
       ?? 00 48 89 D9 48 89 FA 49 89 F0 E8 ?? ?? ?? ?? 90 E9 ?? ?? ?? ??",
   );
   const WINDOW_STATE: Pattern = Pattern::new("48 8B 48 08 4C 69 ?? C8 00 00 00 42 83 3C ?? 02");
   let mut applications = Vec::new();
   for compare in image.scan(COMPARE) {
      let Some(function) = image.function_containing(compare) else {
         continue;
      };
      let Some(code) = function_bytes(image, function) else {
         continue;
      };
      for offset in APPLY.find_in(code) {
         let jump = function + offset + 12;
         let Some(swap) = image
            .read(jump, 5)
            .and_then(|bytes| jump_target(image, bytes, jump))
         else {
            continue;
         };
         if image
            .read(swap, 14)
            .is_none_or(|bytes| SWAP.find_in(bytes) != [0])
         {
            continue;
         }
         let jump = swap + 9;
         let Some(target) = image
            .read(jump, 5)
            .and_then(|bytes| jump_target(image, bytes, jump))
         else {
            continue;
         };
         let Some(code) = function_bytes(image, target) else {
            continue;
         };
         if !calls_palette(image, target, code, build_palette) {
            continue;
         }
         // The window update consumes a 0xC0-byte state by value, then
         // compares its window index against the array of 0xC8-byte slots.
         let window_publishers = WINDOW_PUBLISH
            .find_in(code)
            .into_iter()
            .filter_map(|offset| {
               let publisher = direct_call(image, target + offset + 41)
                  .filter(|&at| THEME_PROLOGUE.at(image, at))
                  .filter(|&at| {
                     function_bytes(image, at).is_some_and(|code| {
                        WINDOW_STATE
                           .find_in(code)
                           .into_iter()
                           .filter(|&offset| {
                              let multiply = code[offset + 6];
                              let compare = code[offset + 14];
                              multiply & 0xC7 == 0xC7
                                 && compare & 0xC7 == 1
                                 && multiply & 0x38 == compare & 0x38
                           })
                           .count()
                           == 1
                     })
                  })?;
               Some(publisher)
            })
            .collect::<Vec<_>>();
         if window_publishers.is_empty() && publishes_global(image, target, code, publish) {
            applications.push((swap, None));
         }
         applications.extend(
            window_publishers
               .into_iter()
               .map(|publisher| (swap, Some(publisher))),
         );
      }
   }
   one("native gradient application", &applications)
}

fn base_theme_setter(
   image: &Image<'_>,
   build_palette: usize,
   publish: usize,
   publish_window: Option<usize>,
) -> Found<usize> {
   const SET: Pattern = Pattern::new(
      "56 48 83 EC ?? 48 89 D6 E8 ?? ?? ?? ?? 48 89 F1 31 D2 49 89 C0 48 83 C4 ?? 5E E9 ?? ?? ?? \
       ??",
   );
   const PUBLISH: Pattern = Pattern::new("49 89 F0 E8 ?? ?? ?? ?? 90");
   let mut setters = Vec::new();
   for site in image.scan(SET) {
      let jump = site + 26;
      let Some(target) = image
         .read(jump, 5)
         .and_then(|bytes| jump_target(image, bytes, jump))
      else {
         continue;
      };
      let Some(code) = function_bytes(image, target) else {
         continue;
      };
      let publishes = publish_window.map_or_else(
         || publishes_global(image, target, code, publish),
         |window| {
            PUBLISH
               .find_in(code)
               .into_iter()
               .any(|offset| direct_call(image, target + offset + 3) == Some(window))
         },
      );
      if image.is_function(site) && calls_palette(image, target, code, build_palette) && publishes {
         setters.push(site);
      }
   }
   one("native base theme setter", &setters)
}

fn gradient_table(image: &Image<'_>, at: usize) -> Option<Vec<Gradient>> {
   const LOOKUP: Pattern = Pattern::new(
      "4C 8D 05 ?? ?? ?? ?? BA ?? ?? ?? ?? 48 85 D2 74 ?? 49 8D 40 68 48 83 C2 98 41 39 88 88 00 \
       00 00",
   );
   let code = image.read(at, 32)?;
   if LOOKUP.find_in(code).as_slice() != [0] {
      return None;
   }
   let start = disasm(code, at, 1)
      .first()?
      .target?
      .checked_add(GRADIENT_SIZE)?;
   let len = usize::try_from(image.read_u32(at + 8)?).ok()?;
   if !(4 * GRADIENT_SIZE..=128 * GRADIENT_SIZE).contains(&len)
      || !len.is_multiple_of(GRADIENT_SIZE)
   {
      return None;
   }
   let gradients = mapped_bytes(image, start, len)?
      .as_chunks::<GRADIENT_SIZE>()
      .0
      .iter()
      .enumerate()
      .map(|(index, data)| {
         let address = start + index * GRADIENT_SIZE;
         let id = named_string(image, address)?.to_owned();
         let label = named_string(image, address + 16)?.to_owned();
         if !(1..=5).contains(&data[0x4C]) {
            return None;
         }
         let base = match data[0x5E] {
            0 => 1, // Light
            1 => 0, // Dark
            _ => return None,
         };
         let mut data = *data;
         let number = image.read_u32(address + GRADIENT_NUMBER)?;
         // Native preset selection uses Darker for the non-adaptive dark
         // presets.
         let base = if base == 0 && data[GRADIENT_TAG] == 0 {
            3
         } else {
            base
         };
         data[GRADIENT_TAG] = u8::from(base == 0 && data[0x5C] == 0);
         Some(Gradient {
            id,
            label,
            data,
            base,
            number,
         })
      })
      .collect::<Option<Vec<_>>>()?;
   gradients
      .iter()
      .any(|gradient| gradient.id == "mint_apple")
      .then_some(gradients)
}

const ICON_PROLOGUE: Prologue = Prologue {
   pattern: Pattern::new("55 41 57 41 56 41 55 41 54 56 57 53 48 81 EC ?? ?? ?? ??"),
   len:     19,
};

pub struct Icons<'a> {
   pub resolve: usize,
   pub commit:  usize,
   pub radio:   Option<IconRadio>,
   pub display: IconDisplay,
   pub assets:  Vec<Icon<'a>>,
}

pub struct IconRadio {
   pub call:    usize,
   pub preview: usize,
}

pub struct IconDisplay {
   pub getter: usize,
   pub calls:  [usize; 2],
}

pub struct Icon<'a> {
   pub id:   String,
   pub webp: &'a [u8],
   pub row:  [usize; ICON_ROW_WORDS],
}

pub fn icons<'a>(image: &'a Image<'_>) -> Found<Icons<'a>> {
   const SEARCH: Pattern = Pattern::new(
      "41 BF ?? ?? ?? ?? 31 DB 4C 8D 35 ?? ?? ?? ?? 49 83 FF 02 72 ?? 4D 89 FC 49 D1 EC 4D 8D 2C \
       1C 49 6B D5 68",
   );
   windows(image)?;
   let site = one("appearance asset lookup", &image.scan(SEARCH))?;
   let resolve = image
      .function_containing(site)
      .filter(|&at| ICON_PROLOGUE.at(image, at))
      .ok_or_else(|| "appearance asset lookup prologue changed".to_owned())?;
   let assets =
      icon_assets(image, site).ok_or_else(|| "appearance icon catalog changed".to_owned())?;
   let select = one(
      "native icon selection",
      &image
         .scan(Pattern::new(
            "41 57 41 56 56 57 53 48 83 EC ?? 4C 89 C3 49 89 D6 48 89 CE 48 8B BC 24 ?? ?? ?? ?? \
             E8 ?? ?? ?? ?? 48 89 C1 49 89 F8 E8 ?? ?? ?? ?? 84 C0 75 ??",
         ))
         .into_iter()
         .filter(|&at| {
            image.is_function(at)
               && image
                  .read(at + 10, 1)
                  .zip(image.read_u32(at + 24))
                  .is_some_and(|(frame, arg)| u32::from(frame[0]) + 0x50 == arg)
         })
         .collect::<Vec<_>>(),
   )?;
   let commit = icon_commit(image, select)?;
   let radio = icon_radio(image)?;
   let display = icon_display(image)?;
   Ok(Icons {
      resolve,
      commit,
      radio,
      display,
      assets,
   })
}

fn icon_commit(image: &Image<'_>, select: usize) -> Found<usize> {
   const COMMIT: Pattern = Pattern::new(
      "84 C0 75 ?? 4C 8D 7C 24 ?? 4C 89 F9 4C 89 F2 49 89 D8 E8 ?? ?? ?? ?? 4C 89 F9 48 89 F2 49 \
       89 F8 E8 ?? ?? ?? ?? 90",
   );
   const CALLBACK: Pattern = Pattern::new("4C 89 C1 E8 ?? ?? ?? ?? 48 85 C0 74 ?? 48 8B 40 18");
   let code = function_bytes(image, select)
      .ok_or_else(|| "native icon selection is not mapped".to_owned())?;
   let call = select + one("native icon commit call", &COMMIT.find_in(code))? + 32;
   direct_call(image, call)
      .filter(|&at| ICON_COMMIT_PROLOGUE.at(image, at))
      .filter(|&at| {
         function_bytes(image, at)
            .is_some_and(|code| CALLBACK.find_in(code) == [ICON_COMMIT_PROLOGUE.len])
      })
      .ok_or_else(|| "native icon commit layout changed".to_owned())
}

fn icon_radio(image: &Image<'_>) -> Found<Option<IconRadio>> {
   const PICK: Prologue = Prologue {
      pattern: Pattern::new("56 57 48 83 EC ?? 4C 89 C6 48 89 CF E8 ?? ?? ?? ??"),
      len:     17,
   };
   const PREVIEW: Pattern = Pattern::new(
      "84 C0 75 ?? 48 8B 47 50 48 8D 4C 24 ?? 48 89 41 20 0F 10 47 30 0F 10 4F 40 0F 29 49 10 0F \
       29 01 48 89 FA 49 89 F0 E8 ?? ?? ?? ??",
   );
   let sites = image
      .scan(PREVIEW)
      .into_iter()
      .filter(|&site| {
         image
            .function_containing(site)
            .is_some_and(|at| PICK.at(image, at))
      })
      .collect::<Vec<_>>();
   if sites.is_empty() {
      return Ok(None);
   }
   let call = one("appearance app-icon preview call", &sites)? + 38;
   let preview = direct_call(image, call)
      .filter(|&at| {
         function_bytes(image, at).is_some_and(|code| {
            Pattern::new("4C 89 C3 48 89 D6 48 89 CF")
               .find_in(code)
               .first()
               == Some(&17)
         })
      })
      .ok_or_else(|| "appearance app-icon preview changed".to_owned())?;
   Ok(Some(IconRadio { call, preview }))
}

fn icon_display(image: &Image<'_>) -> Found<IconDisplay> {
   const PANEL: Pattern = Pattern::new(
      "4C 8D 6D ?? 4C 89 E9 4C 89 FA E8 ?? ?? ?? ?? 90 48 8D 8D ?? ?? ?? ?? 4C 89 E2 4D 89 F8 E8 \
       ?? ?? ?? ?? 90",
   );
   const CLOSURE: Pattern = Pattern::new("4D 89 7C 24 10 4D 89 6C 24 18");
   const INDEX: Pattern = Pattern::new(
      "4C 8D 74 24 ?? 4C 89 F1 4C 89 C2 E8 ?? ?? ?? ?? 45 31 FF 4C 8D 25 ?? ?? ?? ?? 45 31 ED 49 \
       81 FD ?? ?? ?? ?? 74 ?? 4B 8D 0C 2C 4C 89 F2 E8 ?? ?? ?? ?? 84 C0 75 ?? 49 83 C5 28",
   );
   const GETTER: Pattern = Pattern::new(
      "56 57 48 83 EC ?? 48 89 D7 48 89 CE 48 89 D1 E8 ?? ?? ?? ?? 48 85 C0 74 ?? 48 8B 40 10",
   );
   let panel = one("appearance app-icon picker render", &image.scan(PANEL))?;
   let has_row = image
      .function_containing(panel)
      .and_then(|at| function_bytes(image, at))
      .is_some_and(|code| CLOSURE.find_in(code).len() == 1);
   let getter = direct_call(image, panel + 10)
      .filter(|&at| {
         has_row && function_bytes(image, at).is_some_and(|code| GETTER.find_in(code) == [0])
      })
      .ok_or_else(|| "appearance app-icon display layout changed".to_owned())?;

   let index = direct_call(image, panel + 29)
      .ok_or_else(|| "appearance app-icon picker index changed".to_owned())?;
   let code = function_bytes(image, index)
      .ok_or_else(|| "appearance app-icon picker index is not mapped".to_owned())?;
   let index = index
      + one(
         "appearance app-icon picker index read",
         &INDEX.find_in(code),
      )?;
   let table = index + 19;
   let starts_with_default = image.read(table, 7).is_some_and(|bytes| {
      disasm(bytes, table, 1)
         .first()
         .and_then(|line| line.target)
         .and_then(|at| named_string(image, at))
         == Some("AppIcon")
   });
   if direct_call(image, index + 11) != Some(getter) || !starts_with_default {
      return Err("appearance app-icon picker catalog changed".to_owned());
   }
   Ok(IconDisplay {
      getter,
      calls: [panel + 10, index + 11],
   })
}

fn icon_assets<'a>(image: &'a Image<'_>, site: usize) -> Option<Vec<Icon<'a>>> {
   let count = usize::try_from(image.read_u32(site + 2)?).ok()?;
   if !(24..=512).contains(&count) {
      return None;
   }
   let table = disasm(image.read(site + 8, 7)?, site + 8, 1)
      .first()?
      .target?;
   let default_icon = image.find_bytes(b"AppIconBlurple (Default)BrandDarkIcon");
   let name = *default_icon.first()?;
   let names = image
      .pointers_to(name)
      .into_iter()
      .find(|&slot| named_string(image, slot + 16) == Some("Blurple (Default)"))?;
   let mut assets = Vec::new();
   for i in 0..128 {
      let row = names + i * 40;
      let Some(id) = named_string(image, row)
         .filter(|id| id.ends_with("Icon") && id.bytes().all(|c| c.is_ascii_alphanumeric()))
      else {
         break;
      };
      let label = named_string(image, row + 16)?;
      let native = [
         image.read_usize(row)?,
         id.len(),
         image.read_usize(row + 16)?,
         label.len(),
         usize::from(*image.read(row + 32, 1)?.first()?),
      ];
      let file = format!("app-icons/{id}.webp");
      for j in 0..count {
         let row = table + j * 104;
         if named_string(image, row) != Some(file.as_str()) {
            continue;
         }
         let len = image.read_usize(row + 96)?;
         if !(12..=256 * 1024).contains(&len) {
            return None;
         }
         let webp = mapped_bytes(image, image.read_usize(row + 88)?, len)?;
         if webp.get(..4)? != b"RIFF" || webp.get(8..12)? != b"WEBP" {
            return None;
         }
         assets.push(Icon {
            id: id.to_owned(),
            webp,
            row: native,
         });
         break;
      }
   }
   (assets.len() >= 2 && assets.first()?.id == "AppIcon").then_some(assets)
}

fn named_string<'a>(image: &'a Image<'_>, at: usize) -> Option<&'a str> {
   let ptr = image.read_usize(at)?;
   let len = image.read_usize(at + 8)?;
   if !(1..=128).contains(&len) {
      return None;
   }
   let text = std::str::from_utf8(mapped_bytes(image, ptr, len)?).ok()?;
   text.chars().all(|c| !c.is_control()).then_some(text)
}

fn mapped_bytes<'a>(image: &'a Image<'_>, ptr: usize, len: usize) -> Option<&'a [u8]> {
   image.segments.iter().filter(|s| !s.writable).find_map(|s| {
      let begin = ptr.checked_sub(s.addr)?;
      s.bytes.get(begin..begin.checked_add(len)?)
   })
}

fn windows(image: &Image<'_>) -> Found<()> {
   (Abi::of(image) == Abi::Win64)
      .then_some(())
      .ok_or_else(|| "appearance is only mapped on Windows".to_owned())
}
