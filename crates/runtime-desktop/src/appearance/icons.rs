use std::{
   collections::HashMap,
   io::Cursor,
   ptr::null_mut,
   sync::{Condvar, Mutex, OnceLock, PoisonError, atomic::Ordering},
   time::Duration,
};

use super::{ENABLED, PLUGIN, choices, save};
use image_webp::WebPDecoder;
use phoenix_hook::{image::Image, x86};
use phoenix_sigs::desktop_appearance::{self, ICON_PICK_ROW, ICON_ROW_WORDS};
use windows_sys::{
   Win32::{
      Foundation::HWND,
      Graphics::Gdi::{
         BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
      },
      UI::WindowsAndMessaging::{
         CreateIconIndirect, EnumWindows, GetClassNameW, GetPropW, GetWindowThreadProcessId, HICON,
         ICON_BIG, ICON_SMALL, ICONINFO, IsWindowVisible, RemovePropW, SMTO_ABORTIFHUNG,
         SMTO_BLOCK, SMTO_ERRORONEXIT, SendMessageTimeoutW, SetPropW, WM_GETICON, WM_SETICON,
      },
   },
   w,
};

struct Selection {
   desired: Option<(String, usize)>,
   running: bool,
}

struct Icon {
   id: String,
   webp: Box<[u8]>,
   native: [usize; ICON_ROW_WORDS],
}

type SelectIcon = unsafe extern "C" fn(*mut u8, *const u8, usize, usize, *mut u8);
type PickIcon = unsafe extern "C" fn(*const usize, usize, *mut u8);
type GetIcon = unsafe extern "C" fn(*mut usize, *mut u8) -> *mut usize;
type IconAvailable = unsafe extern "C" fn(*mut u8, *mut u8) -> bool;

static SELECT: OnceLock<SelectIcon> = OnceLock::new();
static PICK: OnceLock<PickIcon> = OnceLock::new();
static GET: OnceLock<GetIcon> = OnceLock::new();
static SETTINGS: OnceLock<GetIcon> = OnceLock::new();
static AVAILABLE: OnceLock<IconAvailable> = OnceLock::new();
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
   let prologue = desktop_appearance::SELECT_ICON_PROLOGUE;
   // SAFETY: the locators check the ABI and the loader runs before Discord.
   let select = unsafe {
      image.hook_verified_entry(
         found.select,
         prologue.pattern,
         prologue.len,
         select_icon as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   let _ = SELECT.set(unsafe { std::mem::transmute::<usize, SelectIcon>(select) });
   let pick = unsafe {
      x86::hook_relative_entry(
         image,
         found.pick,
         desktop_appearance::PICK_ICON_PROLOGUE.len,
         pick_icon as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   let _ = PICK.set(unsafe { std::mem::transmute::<usize, PickIcon>(pick) });
   let prologue = desktop_appearance::ICON_SETTINGS_PROLOGUE;
   let settings = unsafe {
      image.hook_verified_entry(
         found.settings,
         prologue.pattern,
         prologue.len,
         icon_settings as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   let _ = SETTINGS.set(unsafe { std::mem::transmute::<usize, GetIcon>(settings) });
   let get =
      unsafe { x86::hook_relative_entry(image, found.get, 20, get_icon as *const () as usize) }
         .map_err(|err| err.to_string())?;
   let _ = GET.set(unsafe { std::mem::transmute::<usize, GetIcon>(get) });
   let available = unsafe {
      x86::hook_relative_entry(
         image,
         found.available,
         17,
         icon_available as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   let _ = AVAILABLE.set(unsafe { std::mem::transmute::<usize, IconAvailable>(available) });
   let assets = found
      .assets
      .into_iter()
      .map(|icon| Icon {
         id: icon.id,
         webp: icon.webp.into(),
         native: icon.native,
      })
      .collect();
   let _ = ASSETS.set(assets);
   log::info!("appearance: installed native app icon hooks");
   Ok(())
}

fn catalog() -> Option<&'static [Icon]> {
   ASSETS.get().map(Vec::as_slice)
}

extern "C" fn select_icon(host: *mut u8, name: *const u8, len: usize, action: usize, app: *mut u8) {
   if remember_icon(name, len) {
      return;
   }
   // SAFETY: forwards the native action with its original arguments.
   unsafe { SELECT.wait()(host, name, len, action, app) };
}

extern "C" fn pick_icon(option: *const usize, event: usize, app: *mut u8) {
   // SAFETY: the locator verified the catalog row in this native radio closure.
   let row = option.wrapping_byte_add(ICON_PICK_ROW);
   let (name, len) = unsafe { (row.read(), row.add(1).read()) };
   if remember_icon(name as *const u8, len) {
      return;
   }
   // SAFETY: forwards the native action with its original arguments.
   unsafe { PICK.wait()(option, event, app) };
}

fn remember_icon(name: *const u8, len: usize) -> bool {
   if ENABLED.load(Ordering::Acquire)
      && (1..=64).contains(&len)
      && let Some(assets) = catalog()
      && let Some(name) = x86::read_memory(name.addr(), len)
      && let Some(icon) = assets.iter().find(|icon| icon.id.as_bytes() == name)
   {
      save(|choices| choices.icon = Some(icon.id.clone()));
      select(PLUGIN, &icon.id);
      crate::modal::force_redraw();
      return true;
   }
   false
}

fn selected_icon() -> Option<&'static Icon> {
   if ENABLED.load(Ordering::Acquire)
      && let Some(assets) = catalog()
      && let Some(id) = &choices().icon
   {
      return assets.iter().find(|icon| icon.id == *id);
   }
   None
}

extern "C" fn get_icon(out: *mut usize, app: *mut u8) -> *mut usize {
   if let Some(icon) = selected_icon() {
      // SAFETY: the getter initializes the caller's 40-byte return slot
      // with a record whose string data stays mapped for the process.
      unsafe { out.copy_from_nonoverlapping(icon.native.as_ptr(), icon.native.len()) };
      return out;
   }
   // SAFETY: forwards the native getter with its original arguments.
   unsafe { GET.wait()(out, app) }
}

extern "C" fn icon_settings(out: *mut usize, app: *mut u8) -> *mut usize {
   // SAFETY: the native getter initializes the two icon rows and its flags.
   let result = unsafe { SETTINGS.wait()(out, app) };
   if let Some(icon) = selected_icon() {
      // SAFETY: the second row starts at byte 40 and contains only static
      // catalog data. The first row uses the same layout with an absence tag.
      unsafe {
         out.copy_from_nonoverlapping(icon.native.as_ptr(), icon.native.len());
         out.add(icon.native.len())
            .copy_from_nonoverlapping(icon.native.as_ptr(), icon.native.len());
      }
   }
   result
}

extern "C" fn icon_available(host: *mut u8, app: *mut u8) -> bool {
   if ENABLED.load(Ordering::Acquire) && ASSETS.get().is_some() {
      return true;
   }
   // SAFETY: forwards the native availability check with its original arguments.
   unsafe { AVAILABLE.wait()(host, app) }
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
