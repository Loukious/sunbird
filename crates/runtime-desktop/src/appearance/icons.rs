use std::{
   collections::HashMap,
   io::Cursor,
   ptr::null_mut,
   sync::{
      Condvar,
      Mutex,
      OnceLock,
      PoisonError,
      atomic::Ordering,
   },
   time::Duration,
};

use image_webp::WebPDecoder;
use phoenix_hook::{
   image::Image,
   x86,
};
use phoenix_sigs::desktop_appearance::{
   self,
   ICON_ROW_WORDS,
};
use windows_sys::{
   Win32::{
      Foundation::HWND,
      Graphics::Gdi::{
         BITMAPINFO,
         BITMAPINFOHEADER,
         CreateBitmap,
         CreateDIBSection,
         DIB_RGB_COLORS,
         DeleteObject,
      },
      UI::WindowsAndMessaging::{
         CreateIconIndirect,
         EnumWindows,
         GetClassNameW,
         GetPropW,
         GetWindowThreadProcessId,
         HICON,
         ICON_BIG,
         ICON_SMALL,
         ICONINFO,
         IsWindowVisible,
         RemovePropW,
         SMTO_ABORTIFHUNG,
         SMTO_BLOCK,
         SMTO_ERRORONEXIT,
         SendMessageTimeoutW,
         SetPropW,
         WM_GETICON,
         WM_SETICON,
      },
   },
   w,
};

use super::{
   ENABLED,
   PLUGIN,
   choices,
   save,
};

struct Selection {
   desired: Option<(String, usize)>,
   running: bool,
}

struct Icon {
   id:   String,
   webp: Box<[u8]>,
   row:  [usize; ICON_ROW_WORDS],
}

type ApplyIcon = unsafe extern "C" fn(*const usize, usize, *mut u8);
type ReadIcon =
   unsafe extern "C" fn(*mut [usize; ICON_ROW_WORDS], *mut u8) -> *mut [usize; ICON_ROW_WORDS];

static COMMIT: OnceLock<ApplyIcon> = OnceLock::new();
static PREVIEW: OnceLock<ApplyIcon> = OnceLock::new();
static DISPLAY: OnceLock<ReadIcon> = OnceLock::new();
static ASSETS: OnceLock<Vec<Icon>> = OnceLock::new();
static SELECTION: Mutex<Selection> = Mutex::new(Selection {
   desired: None,
   running: false,
});
static CHANGED: Condvar = Condvar::new();

// Window properties disappear when the HWND is destroyed, even if the OS
// reuses its value for a new window before the worker's next pass.
const WINDOW_PROPERTY: *const u16 = w!("Sunbird.AppIcon");

pub fn install(image: &Image<'static>) -> Result<(), String> {
   let found = desktop_appearance::icons(image)?;
   let prologue = desktop_appearance::ICON_COMMIT_PROLOGUE;
   // SAFETY: the locator verifies the native icon record and callback ABI.
   let commit = unsafe {
      image.hook_verified_entry(
         found.commit,
         prologue.pattern,
         prologue.len,
         commit_icon as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   let _ = COMMIT.set(unsafe { std::mem::transmute::<usize, ApplyIcon>(commit) });
   if let Some(radio) = found.radio {
      // SAFETY: this legacy radio action forwards the same icon row and
      // context.
      unsafe {
         let _ = PREVIEW.set(std::mem::transmute::<usize, ApplyIcon>(radio.preview));
         x86::redirect_call(
            image,
            radio.call,
            radio.preview,
            preview_icon as *const () as usize,
         )
      }
      .map_err(|err| err.to_string())?;
   }
   let getter = found.display.getter;
   // SAFETY: both calls initialize the picker's native icon row return slot.
   unsafe {
      let _ = DISPLAY.set(std::mem::transmute::<usize, ReadIcon>(getter));
      for call in found.display.calls {
         x86::redirect_call(image, call, getter, display_icon as *const () as usize)
            .map_err(|err| err.to_string())?;
      }
   }
   let assets = found
      .assets
      .into_iter()
      .map(|icon| {
         Icon {
            id:   icon.id,
            webp: icon.webp.into(),
            row:  icon.row,
         }
      })
      .collect();
   let _ = ASSETS.set(assets);
   log::info!("appearance: installed native app icon hooks");
   Ok(())
}

fn catalog() -> Option<&'static [Icon]> {
   ASSETS.get().map(Vec::as_slice)
}

extern "C" fn display_icon(
   out: *mut [usize; ICON_ROW_WORDS],
   app: *mut u8,
) -> *mut [usize; ICON_ROW_WORDS] {
   // SAFETY: forwards the verified return slot and app context.
   let result = unsafe { DISPLAY.wait()(out, app) };
   if result == out
      && ENABLED.load(Ordering::Acquire)
      && let Some(assets) = catalog()
      && let Some(id) = &choices().icon
      && let Some(icon) = assets.iter().find(|icon| icon.id == *id)
   {
      // SAFETY: the picker borrows this static catalog row for display.
      unsafe { out.write(icon.row) };
   }
   result
}

extern "C" fn commit_icon(row: *const usize, host: usize, app: *mut u8) {
   apply_icon(*COMMIT.wait(), row, host, app);
}

extern "C" fn preview_icon(row: *const usize, host: usize, app: *mut u8) {
   apply_icon(*PREVIEW.wait(), row, host, app);
}

fn apply_icon(original: ApplyIcon, row: *const usize, host: usize, app: *mut u8) {
   let selected = ENABLED
      .load(Ordering::Acquire)
      .then(|| row_icon(row))
      .flatten();
   // SAFETY: invokes the original native callback with its unchanged arguments.
   unsafe { original(row, host, app) };
   if let Some(icon) = selected {
      let id = (icon.id != "AppIcon").then_some(icon.id.as_str());
      save(|choices| choices.icon = id.map(str::to_owned));
      select(PLUGIN, id.unwrap_or_default());
   }
}

fn row_icon(row: *const usize) -> Option<&'static Icon> {
   // SAFETY: the locator verifies the first two words of the native catalog
   // row.
   let (name, len) = unsafe { (row.read(), row.add(1).read()) };
   if !(1..=64).contains(&len) {
      return None;
   }
   let name = x86::read_memory(name, len)?;
   catalog()?.iter().find(|icon| icon.id.as_bytes() == name)
}

pub fn select(owner: &str, id: &str) {
   let Some(assets) = catalog() else { return };
   let mut selection = SELECTION.lock().unwrap_or_else(PoisonError::into_inner);
   if id.is_empty() {
      if selection
         .desired
         .as_ref()
         .is_some_and(|(plugin, _)| plugin == owner)
      {
         selection.desired = None;
         CHANGED.notify_one();
      }
      return;
   }
   let Some(index) = assets.iter().position(|icon| icon.id == id) else {
      return;
   };
   if !selection.running {
      let worker = std::thread::Builder::new()
         .name("sunbird-app-icon".into())
         .spawn(update_windows);
      if let Err(err) = worker {
         log::warn!("app icons: {err}");
         return;
      }
      selection.running = true;
   }
   selection.desired = Some((owner.to_owned(), index));
   drop(selection);
   CHANGED.notify_one();
}

fn update_windows() {
   let Some(assets) = catalog() else { return };
   // Keep the finite catalog of created handles alive for the process. A
   // timed-out WM_SETICON can still deliver and leave one installed.
   let mut handles = HashMap::new();
   let mut originals = HashMap::new();
   let mut selection = SELECTION.lock().unwrap_or_else(PoisonError::into_inner);
   loop {
      let requested = selection.desired.as_ref().map(|(_, index)| *index);
      drop(selection);
      let icon = requested.and_then(|index| {
         *handles.entry(index).or_insert_with(|| {
            let icon = create_icon(&assets[index].webp);
            if icon.is_none() {
               log::warn!("app icons: could not load {}", assets[index].id);
            }
            icon
         })
      });
      apply_to_windows(&mut originals, icon);

      selection = SELECTION.lock().unwrap_or_else(PoisonError::into_inner);
      if requested != selection.desired.as_ref().map(|(_, index)| *index) {
         continue;
      }
      if selection.desired.is_some() || !originals.is_empty() {
         (selection, _) = CHANGED
            .wait_timeout(selection, Duration::from_secs(1))
            .unwrap_or_else(PoisonError::into_inner);
      } else {
         selection = CHANGED
            .wait(selection)
            .unwrap_or_else(PoisonError::into_inner);
      }
   }
}

type WindowIcons = [Option<isize>; 2];

fn apply_to_windows(originals: &mut HashMap<HWND, WindowIcons>, icon: Option<HICON>) {
   if icon.is_none() && originals.is_empty() {
      return;
   }
   let mut windows = Vec::<HWND>::new();
   // SAFETY: the callback only uses this vector during the synchronous call.
   unsafe {
      EnumWindows(
         Some(collect_windows),
         (&raw mut windows).addr().cast_signed(),
      )
   };
   originals.retain(|hwnd, _| {
      windows.contains(hwnd) && !unsafe { GetPropW(*hwnd, WINDOW_PROPERTY) }.is_null()
   });
   for hwnd in windows {
      let Some(icon) = icon else {
         if let Some(original) = originals.get_mut(&hwnd)
            && restore_icons(hwnd, original)
         {
            // SAFETY: our property on this window.
            unsafe { RemovePropW(hwnd, WINDOW_PROPERTY) };
            originals.remove(&hwnd);
         }
         continue;
      };
      // SAFETY: this is our process's GPUI window and the property carries
      // only a nonzero marker.
      if unsafe { IsWindowVisible(hwnd) } == 0 {
         continue;
      }
      if unsafe { SetPropW(hwnd, WINDOW_PROPERTY, std::ptr::dangling_mut()) } == 0 {
         continue;
      }
      let original = originals.entry(hwnd).or_insert([None; 2]);
      for (slot, kind) in original.iter_mut().zip([ICON_BIG, ICON_SMALL]) {
         let Some(current) = icon_message(hwnd, WM_GETICON, kind, 0) else {
            continue;
         };
         if current != icon.addr().cast_signed() {
            slot.get_or_insert(current);
            let _ = icon_message(hwnd, WM_SETICON, kind, icon.addr().cast_signed());
         }
      }
   }
}

fn restore_icons(hwnd: HWND, original: &mut WindowIcons) -> bool {
   for (slot, kind) in original.iter_mut().zip([ICON_BIG, ICON_SMALL]) {
      if let Some(handle) = *slot
         && icon_message(hwnd, WM_SETICON, kind, handle).is_some()
      {
         *slot = None;
      }
   }
   original.iter().all(Option::is_none)
}

unsafe extern "system" fn collect_windows(hwnd: HWND, data: isize) -> i32 {
   let mut pid = 0;
   let mut class = [0_u16; 32];
   // SAFETY: EnumWindows supplies the handle and the collector supplied data.
   unsafe {
      GetWindowThreadProcessId(hwnd, &raw mut pid);
      if pid == std::process::id()
         && GetClassNameW(hwnd, class.as_mut_ptr(), 32) == 11
         && class[..11].iter().copied().eq("Zed::Window".encode_utf16())
      {
         (*(data as *mut Vec<HWND>)).push(hwnd);
      }
   }
   1
}

fn icon_message(hwnd: HWND, message: u32, kind: u32, icon: isize) -> Option<isize> {
   let mut result = 0;
   // SAFETY: hwnd belongs to this process and these messages accept a kind
   // and an icon handle. The out pointer lives until the call returns.
   let sent = unsafe {
      SendMessageTimeoutW(
         hwnd,
         message,
         kind as usize,
         icon,
         SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
         100,
         &raw mut result,
      )
   };
   (sent != 0).then_some(result.cast_signed())
}

fn create_icon(bytes: &[u8]) -> Option<HICON> {
   let mut decoder = WebPDecoder::new(Cursor::new(bytes)).ok()?;
   let (width, height) = decoder.dimensions();
   if !(1..=512).contains(&width) || !(1..=512).contains(&height) {
      return None;
   }
   let width = i32::try_from(width).ok()?;
   let height = i32::try_from(height).ok()?;
   let stride = if decoder.has_alpha() { 4 } else { 3 };
   let mut pixels = vec![0; decoder.output_buffer_size()?];
   decoder.read_image(&mut pixels).ok()?;
   let info = BITMAPINFO {
      bmiHeader: BITMAPINFOHEADER {
         biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).ok()?,
         biWidth: width,
         biHeight: -height,
         biPlanes: 1,
         biBitCount: 32,
         ..Default::default()
      },
      ..Default::default()
   };
   let mut bits = null_mut();
   // SAFETY: a top-down BGRA DIB of the validated dimensions, backed by GDI.
   let color = unsafe {
      CreateDIBSection(
         null_mut(),
         &raw const info,
         DIB_RGB_COLORS,
         &raw mut bits,
         null_mut(),
         0,
      )
   };
   if color.is_null() {
      return None;
   }
   if bits.is_null() {
      // SAFETY: color is a live bitmap created above.
      unsafe { DeleteObject(color) };
      return None;
   }
   // SAFETY: bits covers width * height pixels of four bytes each.
   let bgra =
      unsafe { std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), pixels.len() / stride) };
   for (out, pixel) in bgra.iter_mut().zip(pixels.chunks_exact(stride)) {
      *out = [
         pixel[2],
         pixel[1],
         pixel[0],
         pixel.get(3).copied().unwrap_or(255),
      ];
   }
   // Scan lines for a monochrome CreateBitmap are padded to a WORD boundary.
   let mask_bits =
      vec![
         0_u8;
         (width.cast_unsigned() as usize).div_ceil(16) * 2 * height.cast_unsigned() as usize
      ];
   // SAFETY: GDI copies mask_bits, and CreateIconIndirect copies both bitmaps.
   let icon = unsafe {
      let mask = CreateBitmap(width, height, 1, 1, mask_bits.as_ptr().cast());
      let icon = if mask.is_null() {
         null_mut()
      } else {
         let icon = CreateIconIndirect(&ICONINFO {
            fIcon: 1,
            hbmMask: mask,
            hbmColor: color,
            ..Default::default()
         });
         DeleteObject(mask);
         icon
      };
      DeleteObject(color);
      icon
   };
   (!icon.is_null()).then_some(icon)
}
