//! Windows appearance pickers. The theme publisher and window pool belong to
//! the shared `ManaTheme` engine; these locators cover the local choices.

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
   Prologue,
   locate::mana_theme::ManaTheme,
   one,
};

pub const THEME_PROLOGUE: Prologue = Prologue {
   pattern: Pattern::new("55 41 57 41 56 41 55 41 54 56 57 53 48 81 EC ?? ?? 00 00"),
   len:     19,
};
pub const CLEAR_PROLOGUE: Prologue = Prologue {
   pattern: Pattern::new("55 48 81 EC ?? 00 00 00 48 8D AC 24 ?? 00 00 00"),
   len:     16,
};
pub const COMMIT_PROLOGUE: Prologue = Prologue {
   pattern: Pattern::new("41 57 41 56 41 54 56 57 55 53 48 83 EC ?? 4C 89 CB"),
   len:     17,
};
pub const ICON_COMMIT_PROLOGUE: Prologue = Prologue {
   pattern: Pattern::new("56 57 53 48 83 EC ?? 4C 89 C6 48 89 D7 48 89 CB"),
   len:     16,
};

pub const GRADIENT_SIZE: usize = 0x68;
pub const GRADIENT_NUMBER: usize = 0x20;
pub const GRADIENT_TAG: usize = 0x60;
pub const THEME_STATE_SIZE: usize = 0xC0;
pub const THEME_STATE_GRADIENT: usize = 0x40;
pub const THEME_STATE_BASE: usize = 0xB8;
pub const ICON_ROW_WORDS: usize = 5;

pub struct Theme {
   pub resolve:       usize,
   /// Saves a base theme with an optional preset to the account.
   pub save_account:  usize,
   /// Changes the account's theme: a base, a preset, or the system's.
   pub edit_account:  usize,
   pub commit_local:  usize,
   pub build_palette: usize,
   /// Gives a theme a base's plain colors and no gradient.
   pub clear:         usize,
   /// Gives a theme a gradient, with the colors its panels take from it.
   pub apply:         usize,
   pub publish:       usize,
   pub gradients:     Vec<Gradient>,
}

pub struct Gradient {
   pub id:     String,
   pub label:  String,
   pub data:   [u8; GRADIENT_SIZE],
   pub base:   u8,
   pub number: u32,
}

fn entry(image: &Image<'_>, site: usize, prologue: Prologue) -> Found<usize> {
   image
      .function_containing(site)
      .filter(|&at| {
         prologue.at(image, at)
            && image.read(at, prologue.len).is_some_and(|head| relocatable(head, at))
      })
      .ok_or_else(|| "appearance entry changed".to_owned())
}

fn body<'a>(image: &'a Image<'_>, at: usize) -> Found<&'a [u8]> {
   let (start, end) = image.function_bounds(at).ok_or("missing appearance function")?;
   if start != at {
      return Err("appearance call is not to an entry".into());
   }
   image.read(start, end - start).ok_or_else(|| "missing appearance body".to_owned())
}

fn call(image: &Image<'_>, at: usize) -> Option<usize> {
   let (5, target) = call_target(image, image.read(at, 5)?, at)? else {
      return None;
   };
   Some(target)
}

fn reference(image: &Image<'_>, at: usize) -> Option<usize> {
   disasm(image.read(at, 7)?, at, 1).first()?.target
}

/// The change `edit_account` takes: a word that is [`CHANGE_SYSTEM`] for the
/// system's theme, else whether it picks a preset, and that preset's number.
pub const CHANGE_SYSTEM: u64 = u64::MAX - 1;
pub const CHANGE_HAS_PRESET: usize = 0x38;
pub const CHANGE_PRESET: usize = 0x3C;

pub fn themes(image: &Image<'_>, mana: &ManaTheme) -> Found<Theme> {
   const OUTPUT: Pattern = Pattern::new(
      "44 88 63 68 48 8D B5 ?? ?? ?? ?? B9 0C 00 00 00 48 89 DF F3 48 A5 44 88 6B 60",
   );
   const LOOKUP: Pattern = Pattern::new(
      "48 C1 EE 20 89 F1 E8 ?? ?? ?? ?? 48 85 C0 0F 84 ?? ?? ?? ?? 48 8D 95 ?? ?? ?? ?? B9 0D \
       00 00 00 48 89 D7 48 89 C6 F3 48 A5",
   );
   const PALETTE: Pattern = Pattern::new("80 BF A0 00 00 00 02 48 8D 47 40 4C 0F 45 C0");
   if Abi::of(image) != Abi::Win64
      || mana.size != THEME_STATE_SIZE
      || mana.layout.base_theme != THEME_STATE_BASE
      || mana.layout.gradient_tag != THEME_STATE_GRADIENT + GRADIENT_TAG
      || mana.layout.gradient_none != 2
      || mana.gradient.is_none_or(|layout| layout.at != THEME_STATE_GRADIENT)
      || mana.pool_set.is_none()
   {
      return Err("unsupported ManaTheme layout or window pool".into());
   }
   let result = one("appearance gradient result", &image.scan(OUTPUT))?;
   let resolve = entry(image, result, THEME_PROLOGUE)?;
   let site = resolve + one("appearance preset lookup", &LOOKUP.find_in(body(image, resolve)?))?;
   let lookup = call(image, site + 6).ok_or("missing preset lookup")?;
   let gradients = gradient_table(image, lookup).ok_or("appearance gradient table changed")?;
   let commit_local = local_theme_commit(image, lookup)?;
   let (save_account, edit_account) = account_theme(image, lookup)?;
   let palette = one("appearance gradient palette", &image.scan(PALETTE))?;
   let build_palette = entry(image, palette, THEME_PROLOGUE)?;
   let (clear, apply) = theme_edits(image, build_palette)?;
   Ok(Theme {
      resolve,
      save_account,
      edit_account,
      commit_local,
      build_palette,
      clear,
      apply,
      publish: mana.set_global,
      gradients,
   })
}

/// What setting a base theme and setting a gradient do to a theme before its
/// palette is built, once for a window's theme and once for the app's.
fn theme_edits(image: &Image<'_>, build_palette: usize) -> Found<(usize, usize)> {
   const CLEAR: Pattern = Pattern::new(
      "4C 8D 85 ?? ?? ?? ?? 48 8B 8D ?? ?? ?? ?? 48 8B 95 ?? ?? ?? ?? E8 ?? ?? ?? ?? 90 C6 85 ?? \
       ?? ?? ?? 01 C6 85 ?? ?? ?? ?? 00 48 8D 4D ?? 48 8D 95 ?? ?? ?? ?? E8",
   );
   const APPLY: Pattern = Pattern::new(
      "48 8D 95 ?? ?? ?? ?? 48 89 ?? E8 ?? ?? ?? ?? 90 C6 85 ?? ?? ?? ?? 01 48 8D 4D ?? 48 8D 95 \
       ?? ?? ?? ?? E8",
   );
   const NO_GRADIENT: Pattern = Pattern::new("C6 82 A0 00 00 00 02");
   const IS_GRADIENT: Pattern = Pattern::new("80 79 60 02");
   let edit = |what, site: Pattern, edit: usize, palette: usize| {
      let mut found = image
         .scan(site)
         .into_iter()
         .filter(|&at| call(image, at + palette) == Some(build_palette))
         .filter_map(|at| call(image, at + edit))
         .collect::<Vec<_>>();
      found.dedup();
      one(what, &found)
   };
   let clear = edit("theme base change", CLEAR, 21, 52)?;
   let apply = edit("theme gradient change", APPLY, 10, 34)?;
   one("theme gradient removal", &NO_GRADIENT.find_in(body(image, clear)?))?;
   one("theme gradient check", &IS_GRADIENT.find_in(body(image, apply)?))?;
   if entry(image, clear, CLEAR_PROLOGUE)? != clear || entry(image, apply, THEME_PROLOGUE)? != apply {
      return Err("theme changes moved".into());
   }
   Ok((clear, apply))
}

/// The two functions every theme picker saves to the account with.
fn account_theme(image: &Image<'_>, lookup: usize) -> Found<(usize, usize)> {
   // A preset by its number, with the one name the event reports.
   const PRESET: Pattern = Pattern::new(
      "0F 57 C0 0F 11 44 24 28 48 89 7C 24 20 48 8D 15 ?? ?? ?? ?? 41 B8 01 00 00 00 4C 89 E9 4C \
       8B 4C 24 50 E8 ?? ?? ?? ??",
   );
   const FIND: Pattern = Pattern::new("89 CD E8 ?? ?? ?? ?? 48 85 C0 0F 84");
   const COPY: Pattern = Pattern::new("48 89 F2 E8 ?? ?? ?? ??");
   const SAVE: Pattern = Pattern::new(
      "4C 89 E9 48 89 F2 E8 ?? ?? ?? ?? C6 85 ?? ?? ?? ?? 01 44 89 64 24 28 44 89 74 24 20 4C 89 \
       E9 44 89 FA 49 89 D8 49 89 F9 E8 ?? ?? ?? ??",
   );
   // The edit's own reads of the change, for the event it reports.
   const CHANGE: Pattern = Pattern::new(
      "49 8B 0A 48 83 F9 FE 75 ?? 31 D2 45 31 C9 EB ?? 48 83 F9 FF 74 ?? 4D 8B 4A 08 EB ?? 45 31 \
       C9 41 8B 52 38 45 8B 42 3C",
   );
   let site = one("account theme preset", &image.scan(PRESET))?;
   let (preset, _) = image.function_bounds(site).ok_or("missing account preset")?;
   let find = preset + one("account preset lookup", &FIND.find_in(body(image, preset)?))?;
   if call(image, find + 2) != Some(lookup) {
      return Err("account preset lookup changed".into());
   }
   let edit = call(image, site + 34).ok_or("missing account theme edit")?;
   let site = one("account theme save", &image.scan(SAVE))?;
   let save = entry(image, site, THEME_PROLOGUE)?;
   // Both start from a copy of the account's appearance.
   let copy = call(image, site + 6).ok_or("missing appearance copy")?;
   one("account theme change", &CHANGE.find_in(body(image, edit)?))?;
   if entry(image, edit, THEME_PROLOGUE)? != edit
      || !COPY.find_in(body(image, edit)?).into_iter().any(|at| call(image, edit + at + 3) == Some(copy))
   {
      return Err("account theme edit changed".into());
   }
   Ok((save, edit))
}

fn local_theme_commit(image: &Image<'_>, lookup: usize) -> Found<usize> {
   // The local selection copies thirteen words from the very same preset
   // table as the resolver, or initializes only the None tag at +0x60.
   const APPLY: Pattern = Pattern::new(
      "E8 ?? ?? ?? ?? 48 85 C0 74 ?? 48 8D 7C 24 ?? B9 0D 00 00 00 48 89 C6 F3 48 A5 EB ?? C6 84 \
       24 ?? ?? ?? ?? 02 48 8D 4C 24 ?? 4C 89 FA 4D 89 F0 49 89 D9 E8 ?? ?? ?? ??",
   );
   const COPY: Pattern = Pattern::new("B9 0D 00 00 00 48 89 C7 4C 89 E6 F3 48 A5 C6 40 68 01");
   let sites = image.scan(APPLY).into_iter().filter(|&site| call(image, site) == Some(lookup))
      .collect::<Vec<_>>();
   let site = one("local theme application", &sites)?;
   let commit = call(image, site + 50).ok_or("missing local theme commit")?;
   one("local theme copy", &COPY.find_in(body(image, commit)?))?;
   entry(image, commit, COMMIT_PROLOGUE)
}

fn gradient_table(image: &Image<'_>, at: usize) -> Option<Vec<Gradient>> {
   const SEARCH: Pattern = Pattern::new(
      "31 C0 48 8D 15 ?? ?? ?? ?? 45 31 C0 41 39 4C 10 20 74 ?? 49 83 C0 68 49 81 F8 ?? ?? ?? ?? \
       75 ?? C3 4C 01 C2 48 89 D0 C3",
   );
   if SEARCH.find_in(image.read(at, 40)?) != [0] {
      return None;
   }
   let start = reference(image, at + 2)?;
   let len = usize::try_from(image.read_u32(at + 26)?).ok()?;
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
            0 => 1,
            1 if data[GRADIENT_TAG] == 0 => 3,
            1 => 0,
            _ => return None,
         };
         let mut data = *data;
         let number = image.read_u32(address + GRADIENT_NUMBER)?;
         data[GRADIENT_TAG] = u8::from(base == 0 && data[0x5C] == 0);
         Some(Gradient { id, label, data, base, number })
      })
      .collect::<Option<Vec<_>>>()?;
   gradients.iter().any(|gradient| gradient.id == "mint_apple").then_some(gradients)
}

pub struct Icons<'a> {
   pub commit:  usize,
   pub getter:  usize,
   pub calls:   [usize; 2],
   pub assets:  Vec<Icon<'a>>,
}

pub struct Icon<'a> {
   pub id:   String,
   pub webp: &'a [u8],
   pub row:  [usize; ICON_ROW_WORDS],
}

pub fn icons<'a>(image: &'a Image<'_>) -> Found<Icons<'a>> {
   const SELECT: Pattern = Pattern::new(
      "41 57 41 56 56 57 53 48 83 EC ?? 4C 89 C3 49 89 D6 48 89 CE 48 8B BC 24 ?? ?? ?? ?? \
       E8 ?? ?? ?? ?? 48 89 C1 49 89 F8 E8 ?? ?? ?? ?? 84 C0 75 ??",
   );
   const COMMIT: Pattern = Pattern::new(
      "84 C0 75 ?? 4C 8D 7C 24 ?? 4C 89 F9 4C 89 F2 49 89 D8 E8 ?? ?? ?? ?? 4C 89 F9 48 89 F2 49 \
       89 F8 E8 ?? ?? ?? ?? 90",
   );
   const CALLBACK: Pattern = Pattern::new("4C 89 C1 E8 ?? ?? ?? ?? 48 85 C0 74 ?? 48 8B 80 ?? ?? 00 00");
   const PANEL: Pattern = Pattern::new(
      "4C 8D 6D ?? 4C 89 E9 4C 89 FA E8 ?? ?? ?? ?? 90 48 8D 8D ?? ?? ?? ?? 4C 89 E2 4D 89 F8 E8 \
       ?? ?? ?? ?? 90",
   );
   const INDEX: Pattern = Pattern::new(
      "4C 8D 6C 24 ?? 4C 89 E9 4C 89 44 24 ?? 4C 89 C2 E8 ?? ?? ?? ?? 41 8A 5D 20 49 8B 45 00",
   );
   const GETTER: Pattern = Pattern::new(
      "56 57 48 83 EC ?? 48 89 D7 48 89 CE 48 89 D1 E8 ?? ?? ?? ?? 48 85 C0 74 ?? 48 8B 80 ?? ?? 00 00",
   );
   if Abi::of(image) != Abi::Win64 {
      return Err("app icons require Windows".into());
   }
   let select = one("icon selection", &image.scan(SELECT))?;
   let site = select + one("icon commit", &COMMIT.find_in(body(image, select)?))?;
   let commit = call(image, site + 32).ok_or("missing icon commit")?;
   let panel = one("app-icon picker", &image.scan(PANEL))?;
   let getter = call(image, panel + 10).ok_or("missing icon picker getter")?;
   let index = call(image, panel + 29).ok_or("missing icon picker index")?;
   let code = body(image, index)?;
   let read = index + one("icon picker index read", &INDEX.find_in(code))? + 16;
   // The adjacent getter and setter slots belong to the same host interface.
   if entry(image, commit, ICON_COMMIT_PROLOGUE)? != commit
      || CALLBACK.find_in(body(image, commit)?) != [ICON_COMMIT_PROLOGUE.len]
      || GETTER.find_in(body(image, getter)?) != [0]
      || call(image, read) != Some(getter)
      || call(image, getter + 15) != call(image, commit + 19)
      || image.read_u32(getter + 28).and_then(|slot| slot.checked_add(8)) != image.read_u32(commit + 32)
   {
      return Err("app-icon callbacks changed".into());
   }
   let assets = icon_assets(image, index, code).ok_or("appearance icon catalog changed")?;
   Ok(Icons { commit, getter, calls: [panel + 10, read], assets })
}

fn icon_assets<'a>(image: &'a Image<'_>, index: usize, code: &[u8]) -> Option<Vec<Icon<'a>>> {
   const SEARCH: Pattern = Pattern::new(
      "41 BC ?? ?? ?? ?? 45 31 FF 4C 8D 35 ?? ?? ?? ?? 4D 89 FD 4C 89 E3 48 D1 EB 49 01 DF 49 6B C7 68",
   );
   const ROWS: Pattern = Pattern::new("4C 8B 2D ?? ?? ?? ?? 41 38 5C 35 00 75 ?? 4D 39 7C 35 E8");
   const END: Pattern = Pattern::new("48 83 C6 28 48 81 FE ?? ?? ?? ?? 75");
   // Every embedded asset folder has its own copy of this search.
   let mut tables = image
      .scan(SEARCH)
      .into_iter()
      .filter_map(|site| {
         let count = usize::try_from(image.read_u32(site + 2)?).ok()?;
         let table = reference(image, site + 9)?;
         ((24..=512).contains(&count)
            && (0..count).any(|i| {
               named_string(image, table + i * 104) == Some("app-icons/AppIcon.webp")
            }))
         .then_some((table, count))
      })
      .collect::<Vec<_>>();
   tables.sort_unstable();
   tables.dedup();
   let [(table, count)] = tables[..] else {
      return None;
   };
   let row = index + one("icon rows", &ROWS.find_in(code)).ok()?;
   let names = image.read_usize(reference(image, row)?)?;
   let end = index + one("icon catalog end", &END.find_in(code)).ok()?;
   let len = usize::try_from(image.read_u32(end + 7)?).ok()?.checked_sub(32)?;
   if !(80..=5120).contains(&len) || !len.is_multiple_of(40) {
      return None;
   }
   mapped_bytes(image, names, len)?;
   let mut assets = Vec::new();
   for offset in (0..len).step_by(40) {
      let row = names + offset;
      let id = named_string(image, row)
         .filter(|id| id.ends_with("Icon") && id.bytes().all(|c| c.is_ascii_alphanumeric()))?;
      let label = named_string(image, row + 16)?;
      let native = [
         image.read_usize(row)?,
         id.len(),
         image.read_usize(row + 16)?,
         label.len(),
         usize::from(*image.read(row + 32, 1)?.first()?),
      ];
      let file = format!("app-icons/{id}.webp");
      let asset = (0..count).map(|i| table + i * 104)
         .find(|&at| named_string(image, at) == Some(file.as_str()))?;
      let size = image.read_usize(asset + 96)?;
      if !(12..=256 * 1024).contains(&size) {
         return None;
      }
      let webp = mapped_bytes(image, image.read_usize(asset + 88)?, size)?;
      if webp.get(..4)? != b"RIFF" || webp.get(8..12)? != b"WEBP" {
         return None;
      }
      assets.push(Icon { id: id.to_owned(), webp, row: native });
   }
   (assets.first()?.id == "AppIcon").then_some(assets)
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
