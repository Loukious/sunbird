//! Getting this library and its settings into the engine's process.

use std::{
   ffi::{
      OsStr,
      c_void,
   },
   io,
   os::windows::ffi::OsStrExt as _,
   path::Path,
   ptr::{
      NonNull,
      null,
      null_mut,
   },
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicPtr,
         Ordering,
      },
   },
};

use phoenix_hook::{
   Inline,
   image::Image,
};
use phoenix_sigs::media_engine as sigs;
use windows_sys::Win32::{
   Foundation::{
      CloseHandle,
      GENERIC_READ,
      INVALID_HANDLE_VALUE,
      SetLastError,
   },
   Storage::FileSystem::{
      CreateFileW,
      FILE_SHARE_READ,
      OPEN_EXISTING,
   },
   System::{
      Diagnostics::{
         Debug::WriteProcessMemory,
         ToolHelp::{
            CreateToolhelp32Snapshot,
            PROCESSENTRY32W,
            Process32FirstW,
            Process32NextW,
            TH32CS_SNAPPROCESS,
         },
      },
      LibraryLoader::{
         DONT_RESOLVE_DLL_REFERENCES,
         GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
         GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
         GetModuleFileNameW,
         GetModuleHandleExW,
         GetModuleHandleW,
         GetProcAddress,
         LOAD_LIBRARY_AS_DATAFILE,
         LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE,
         LOAD_LIBRARY_AS_IMAGE_RESOURCE,
      },
      Memory::{
         CreateFileMappingW,
         FILE_MAP_ALL_ACCESS,
         FILE_MAP_READ,
         MEM_COMMIT,
         MEM_RESERVE,
         MapViewOfFile,
         MapViewOfFileEx,
         OpenFileMappingW,
         PAGE_READONLY,
         PAGE_READWRITE,
         SEC_IMAGE_NO_EXECUTE,
         UnmapViewOfFile,
         VirtualAllocEx,
      },
      Threading::{
         PROCESS_INFORMATION,
         QueueUserAPC,
      },
   },
};

use super::Settings;

/// Whether this process is the engine's.
#[must_use]
pub fn is_engine() -> bool {
   std::env::current_exe().is_ok_and(|exe| {
      exe.file_name()
         .is_some_and(|name| name.eq_ignore_ascii_case(sigs::PROCESS))
   })
}

/// # Safety
///
/// `text` is null or NUL-terminated.
const unsafe fn units<'a>(text: *const u16) -> &'a [u16] {
   if text.is_null() {
      return &[];
   }
   let mut len = 0;
   // SAFETY: NUL-terminated per the caller.
   while unsafe { *text.add(len) } != 0 {
      len += 1;
   }
   // SAFETY: `len` units were just read.
   unsafe { std::slice::from_raw_parts(text, len) }
}

/// Whether `CreateProcessW(app, command)` starts the engine beside this
/// executable.
///
/// # Safety
///
/// Both are null or NUL-terminated.
pub unsafe fn starts_engine(app: *const u16, command: *const u16) -> bool {
   // SAFETY: forwarded from the caller.
   let (app, command) = unsafe { (units(app), units(command)) };
   let exe = if app.is_empty() {
      let quoted = command.first() == Some(&u16::from(b'"'));
      let end = if quoted { b'"' } else { b' ' };
      command[usize::from(quoted)..]
         .split(|&unit| unit == u16::from(end))
         .next()
         .unwrap_or_default()
   } else {
      app
   };
   let exe = String::from_utf16_lossy(exe);
   let exe = Path::new(&exe);
   exe.file_name()
      .is_some_and(|name| name.eq_ignore_ascii_case(sigs::PROCESS))
      && std::env::current_exe().is_ok_and(|me| {
         exe.parent().zip(me.parent()).is_some_and(|(theirs, ours)| {
            theirs.as_os_str().eq_ignore_ascii_case(ours.as_os_str())
         })
      })
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
   text.as_ref().encode_wide().chain([0]).collect()
}

fn check(ok: bool) -> io::Result<()> {
   if ok { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// The settings page's name, after the process id of the Discord it is for.
fn page_name(discord: u32) -> Vec<u16> {
   wide(format!("Local\\Sunbird.MediaEngine.{discord}"))
}

pub fn share_settings() -> io::Result<&'static Settings> {
   let name = page_name(std::process::id());
   // SAFETY: the name is NUL-terminated and the page is backed by the paging
   // file. It starts zeroed, which is every setting off.
   let mapping = unsafe {
      CreateFileMappingW(
         INVALID_HANDLE_VALUE,
         null(),
         PAGE_READWRITE,
         0,
         u32::try_from(size_of::<Settings>()).unwrap_or(u32::MAX),
         name.as_ptr(),
      )
   };
   check(!mapping.is_null())?;
   // The handle stays open, so the name lasts as long as this process.
   view(mapping)
}

pub fn open_settings() -> io::Result<&'static Settings> {
   let name = page_name(parent()?);
   // SAFETY: the name is NUL-terminated.
   let mapping = unsafe { OpenFileMappingW(FILE_MAP_ALL_ACCESS, 0, name.as_ptr()) };
   check(!mapping.is_null())?;
   view(mapping)
}

fn view(mapping: *mut c_void) -> io::Result<&'static Settings> {
   // SAFETY: a live mapping of at least `Settings`' size.
   let page =
      unsafe { MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, size_of::<Settings>()) }.Value;
   check(!page.is_null())?;
   // SAFETY: the view is page-aligned, never unmapped, and holds only atomics,
   // for which any bytes are valid.
   Ok(unsafe { &*page.cast::<Settings>() })
}

/// The process that started this one.
fn parent() -> io::Result<u32> {
   // SAFETY: takes a snapshot of the process list.
   let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
   check(snapshot != INVALID_HANDLE_VALUE)?;
   let mut entry = PROCESSENTRY32W {
      dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(u32::MAX),
      ..Default::default()
   };
   let me = std::process::id();
   let mut found = Err(io::ErrorKind::NotFound.into());
   // SAFETY: `entry` has its size set and outlives each call.
   let mut more = unsafe { Process32FirstW(snapshot, &raw mut entry) };
   while more != 0 {
      if entry.th32ProcessID == me {
         found = Ok(entry.th32ParentProcessID);
         break;
      }
      // SAFETY: as above.
      more = unsafe { Process32NextW(snapshot, &raw mut entry) };
   }
   // SAFETY: the snapshot is closed once.
   unsafe { CloseHandle(snapshot) };
   found
}

/// Runs `read` on the engine library beside this executable, mapped as an
/// image that can't run. Loading it would start a second engine here.
pub fn with_library<T>(read: impl FnOnce(&Image<'_>) -> T) -> io::Result<T> {
   let path = std::env::current_exe()?.with_file_name(sigs::LIBRARY);
   map_library(&path, read)
}

pub fn map_library<T>(path: &Path, read: impl FnOnce(&Image<'_>) -> T) -> io::Result<T> {
   let path = wide(path);
   // SAFETY: a NUL-terminated path, opened to read.
   let file = unsafe {
      CreateFileW(
         path.as_ptr(),
         GENERIC_READ,
         FILE_SHARE_READ,
         null(),
         OPEN_EXISTING,
         0,
         null_mut(),
      )
   };
   check(file != INVALID_HANDLE_VALUE)?;
   // SAFETY: `file` is open, and each handle is closed once it is mapped.
   let page = unsafe {
      let mapping = CreateFileMappingW(
         file,
         null(),
         PAGE_READONLY | SEC_IMAGE_NO_EXECUTE,
         0,
         0,
         null(),
      );
      let failed = io::Error::last_os_error();
      CloseHandle(file);
      if mapping.is_null() {
         return Err(failed);
      }
      let mut page = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
      let failed = io::Error::last_os_error();
      // Windows relocates an image for the address in its header, which is
      // where its pointers are right.
      if let Some(base) = image_base(page.Value.cast()).filter(|&base| base != page.Value as usize) {
         let there = MapViewOfFileEx(mapping, FILE_MAP_READ, 0, 0, 0, base as *const c_void);
         if !there.Value.is_null() {
            UnmapViewOfFile(page);
            page = there;
         }
      }
      CloseHandle(mapping);
      if page.Value.is_null() {
         return Err(failed);
      }
      page
   };
   // SAFETY: the view is a whole PE image, and `read` ends before it goes.
   let result = unsafe { Image::mapped(page.Value) }.map(|image| read(&image));
   // SAFETY: nothing borrows the view any more.
   unsafe { UnmapViewOfFile(page) };
   result.ok_or_else(|| io::ErrorKind::InvalidData.into())
}

/// The address in the header of the PE32+ image at `page`.
///
/// # Safety
///
/// `page` is null or a whole mapped image.
unsafe fn image_base(page: *const u8) -> Option<usize> {
   if page.is_null() {
      return None;
   }
   // SAFETY: a mapped image starts with its headers, checked by Windows.
   unsafe {
      let header = page.add(0x3C).cast::<u32>().read_unaligned() as usize;
      let optional = page.add(header + 24);
      (optional.cast::<u16>().read_unaligned() == 0x020B)
         .then(|| optional.add(24).cast::<usize>().read_unaligned())
   }
}

type LoadLibraryExW = unsafe extern "system" fn(*const u16, *mut c_void, u32) -> *mut c_void;

static LOAD_LIBRARY: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static ON_LOAD: Mutex<Option<fn()>> = Mutex::new(None);

/// Runs `patch` once this process loads the engine library, before whoever
/// loads it can call into it.
pub fn on_library_load(patch: fn()) -> Result<(), String> {
   *ON_LOAD.lock().unwrap_or_else(PoisonError::into_inner) = Some(patch);
   let kernelbase = wide("kernelbase.dll");
   // SAFETY: NUL-terminated names, and kernelbase is loaded in every process.
   let target = unsafe {
      GetProcAddress(
         GetModuleHandleW(kernelbase.as_ptr()),
         c"LoadLibraryExW".as_ptr().cast(),
      )
   };
   let target = target.and_then(|target| NonNull::new(target as *mut c_void));
   let detour = NonNull::new((load_library as *const ()).cast_mut().cast());
   let (Some(target), Some(detour)) = (target, detour) else {
      return Err("no LoadLibraryExW in kernelbase".to_owned());
   };
   // SAFETY: before Discord's threads run; the detour has LoadLibraryExW's
   // signature and reads the original from the slot sunhook fills first.
   unsafe { Inline::attach_into(target, detour, &LOAD_LIBRARY) }
      .map(drop)
      .map_err(|err| err.to_string())
}

unsafe extern "system" fn load_library(
   name: *const u16,
   file: *mut c_void,
   flags: u32,
) -> *mut c_void {
   const AS_DATA: u32 = DONT_RESOLVE_DLL_REFERENCES
      | LOAD_LIBRARY_AS_DATAFILE
      | LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE
      | LOAD_LIBRARY_AS_IMAGE_RESOURCE;

   // SAFETY: sunhook stores the original before the jump goes in, and the
   // caller's arguments go on unchanged.
   let module = unsafe {
      let original = std::mem::transmute::<*mut c_void, LoadLibraryExW>(
         LOAD_LIBRARY.load(Ordering::Acquire),
      );
      original(name, file, flags)
   };
   // SAFETY: `name` is NUL-terminated, as the load that just worked needed.
   if !module.is_null() && flags & AS_DATA == 0 && unsafe { names_library(name) } {
      let error = io::Error::last_os_error();
      let patch = ON_LOAD
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .take();
      if let Some(patch) = patch {
         patch();
      }
      // SAFETY: leaves the thread's error as the load did.
      unsafe { SetLastError(error.raw_os_error().unwrap_or(0).cast_unsigned()) };
   }
   module
}

/// # Safety
///
/// `name` is null or NUL-terminated.
unsafe fn names_library(name: *const u16) -> bool {
   // SAFETY: forwarded from the caller.
   let name = unsafe { units(name) };
   name
      .len()
      .checked_sub(sigs::LIBRARY.len())
      .is_some_and(|start| {
         name[start..]
            .iter()
            .zip(sigs::LIBRARY.bytes())
            .all(|(&unit, byte)| {
               u8::try_from(unit).is_ok_and(|unit| unit.eq_ignore_ascii_case(&byte))
            })
      })
}

/// This library's own path.
fn library() -> io::Result<Vec<u16>> {
   let mut module = null_mut();
   // SAFETY: the address is a function in this library.
   check(unsafe {
      GetModuleHandleExW(
         GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
         (library as *const ()).cast(),
         &raw mut module,
      ) != 0
   })?;
   let mut path = vec![0_u16; 1024];
   // SAFETY: `path` holds as many units as it says.
   let len = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), 1024) } as usize;
   if len == 0 || len >= path.len() {
      return Err(io::Error::last_os_error());
   }
   path.truncate(len + 1);
   Ok(path)
}

/// Queues this library's load on the suspended main thread, as the launcher
/// does for Discord. kernel32 sits at the same address in every process of a
/// boot.
///
/// # Safety
///
/// `info` holds a live, suspended process this one started.
pub unsafe fn load_into(info: *const PROCESS_INFORMATION) -> io::Result<()> {
   let library = library()?;
   let size = size_of_val(library.as_slice());
   let kernel = wide("kernel32.dll");
   // SAFETY: the handles are live per the caller, `remote` holds `size` bytes,
   // and LoadLibraryW takes one pointer as an APC does.
   unsafe {
      let info = info.read_unaligned();
      let remote = VirtualAllocEx(
         info.hProcess,
         null(),
         size,
         MEM_COMMIT | MEM_RESERVE,
         PAGE_READWRITE,
      );
      check(!remote.is_null())?;
      check(
         WriteProcessMemory(
            info.hProcess,
            remote,
            library.as_ptr().cast(),
            size,
            null_mut(),
         ) != 0,
      )?;
      let load = GetProcAddress(
         GetModuleHandleW(kernel.as_ptr()),
         c"LoadLibraryW".as_ptr().cast(),
      )
      .ok_or_else(io::Error::last_os_error)?;
      let load =
         std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(usize)>(
            load,
         );
      check(QueueUserAPC(Some(load), info.hThread, remote as usize) != 0)
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn recognizes_only_the_engine_beside_discord() {
      let dir = std::env::current_exe().unwrap();
      let dir = dir.parent().unwrap().display().to_string();
      let starts = |app: Option<String>, command: String| {
         let app = app.map(wide);
         let command = wide(command);
         // SAFETY: both are NUL-terminated.
         unsafe {
            starts_engine(
               app.as_ref().map_or(null(), Vec::as_ptr),
               command.as_ptr(),
            )
         }
      };
      assert!(starts(None, format!("\"{dir}\\discord_media.exe\" --log-dir x")));
      assert!(starts(Some(format!("{dir}\\Discord_Media.exe")), "x".to_owned()));
      assert!(!starts(None, "\"C:\\other\\discord_media.exe\"".to_owned()));
      assert!(!starts(None, format!("\"{dir}\\helper.exe\" discord_media.exe")));
      assert!(!starts(None, String::new()));
   }
}
