//! Local gradients and window icons backed by Desktop Phoenix's appearance catalog.

mod icons;

use std::{
   mem::MaybeUninit,
   path::{Path, PathBuf},
   sync::{
      Mutex, OnceLock, PoisonError,
      atomic::{AtomicBool, AtomicUsize, Ordering},
   },
};

use phoenix_hook::image::Image;
use phoenix_runtime::Chosen;
use phoenix_sigs::desktop_appearance::{
   self, Gradient, THEME_PICK_NUMBER, THEME_STATE_BASE, THEME_STATE_GRADIENT, THEME_STATE_SIZE,
};

const PLUGIN: &str = "fakenitro";

type ResolveTheme = unsafe extern "C" fn(*mut u8, *const u8, *const u8, u8, u8) -> *mut u8;
type BuildPalette = unsafe extern "C" fn(*mut u8, *const u8) -> *mut u8;
type PublishTheme = unsafe extern "C" fn(*mut u8, *mut u8);
type PublishWindowTheme = unsafe extern "C" fn(usize, *mut u8, *mut u8);
type ApplyGradient = unsafe extern "C" fn(*const u8, *mut u8);
type SetBaseTheme = unsafe extern "C" fn(u32, *mut u8);
type SelectTheme = unsafe extern "C" fn(*mut u8, u32, usize, usize, *mut u8);
type PickTheme = unsafe extern "C" fn(*mut u8, usize, usize, *mut u8);
type ApplyLocalTheme = unsafe extern "C" fn(u32, usize, usize, *mut u8);
type ClearTheme = unsafe extern "C" fn(*mut u8, *const u8, usize, *mut u8);
type UseLocalTheme = unsafe extern "C" fn(*const u8) -> bool;

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Choices {
   theme: Option<String>,
   icon: Option<String>,
}

static RESOLVE: OnceLock<ResolveTheme> = OnceLock::new();
static BUILD_PALETTE: OnceLock<BuildPalette> = OnceLock::new();
static PUBLISH: OnceLock<PublishTheme> = OnceLock::new();
static PUBLISH_WINDOW: OnceLock<PublishWindowTheme> = OnceLock::new();
static APPLY_GRADIENT: OnceLock<ApplyGradient> = OnceLock::new();
static SET_BASE: OnceLock<SetBaseTheme> = OnceLock::new();
static SELECT: OnceLock<SelectTheme> = OnceLock::new();
static PICK: OnceLock<PickTheme> = OnceLock::new();
static APPLY_LOCAL: OnceLock<(usize, ApplyLocalTheme)> = OnceLock::new();
static CLEAR: OnceLock<ClearTheme> = OnceLock::new();
static USE_LOCAL: OnceLock<UseLocalTheme> = OnceLock::new();
static THEMES: OnceLock<Vec<Gradient>> = OnceLock::new();
static THEME: AtomicUsize = AtomicUsize::new(usize::MAX);
static ENABLED: AtomicBool = AtomicBool::new(false);
static PATH: OnceLock<PathBuf> = OnceLock::new();
static CHOICES: OnceLock<Mutex<Choices>> = OnceLock::new();

pub fn install(
   image: &Image<'static>,
   home: &Path,
   themes: Result<desktop_appearance::Theme, String>,
) {
   let path = home.join("appearance.json");
   let choices = std::fs::read(&path)
      .ok()
      .and_then(|bytes| serde_json::from_slice(&bytes).ok())
      .unwrap_or_else(|| Choices {
         theme: legacy_choice(home, "clientTheme"),
         icon: legacy_choice(home, "appIcon"),
      });
   let _ = PATH.set(path);
   let _ = CHOICES.set(Mutex::new(choices));
   ENABLED.store(
      phoenix_runtime::js::installed_plugin_enabled(home, PLUGIN),
      Ordering::Release,
   );
   crate::health::record(
      "color_themes",
      crate::health::Kind::Feature,
      themes.and_then(|found| install_themes(image, found)),
   );
   crate::health::record("app_icons", crate::health::Kind::Feature, icons::install(image));
}

fn legacy_choice(home: &Path, key: &str) -> Option<String> {
   match phoenix_runtime::js::installed_plugin_choice(home, PLUGIN, key)? {
      Chosen::Text(id) if !id.is_empty() => Some(id),
      _ => None,
   }
}

fn choices() -> std::sync::MutexGuard<'static, Choices> {
   CHOICES
      .wait()
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
}

fn save(edit: impl FnOnce(&mut Choices)) {
   let mut choices = choices();
   edit(&mut choices);
   let path = PATH.wait();
   let result = (|| -> Result<(), Box<dyn std::error::Error>> {
      let bytes = serde_json::to_vec(&*choices)?;
      let next = path.with_extension(format!("{}.new", std::process::id()));
      std::fs::write(&next, bytes)?;
      if let Err(err) = std::fs::rename(&next, path) {
         let _ = std::fs::remove_file(next);
         return Err(err.into());
      }
      Ok(())
   })();
   if let Err(err) = result {
      log::warn!("appearance: could not save the local choice: {err}");
   }
}

fn install_themes(image: &Image<'static>, found: desktop_appearance::Theme) -> Result<(), String> {
   let selected = choices()
      .theme
      .as_ref()
      .and_then(|id| found.gradients.iter().position(|theme| theme.id == *id));
   let hook = |address, prologue: phoenix_sigs::Prologue, detour| {
      // SAFETY: runs before Discord's threads. The locators checked each
      // native ABI and the detours use the same signatures.
      unsafe { image.hook_verified_entry(address, prologue.pattern, prologue.len, detour) }
         .map_err(|err| err.to_string())
   };
   let resolve = hook(
      found.resolve,
      desktop_appearance::THEME_PROLOGUE,
      resolve_theme as *const () as usize,
   )?;
   // SAFETY: each trampoline resumes the original function with the same ABI.
   let _ = RESOLVE.set(unsafe { std::mem::transmute::<usize, ResolveTheme>(resolve) });
   let build_palette = hook(
      found.build_palette,
      desktop_appearance::BUILD_PALETTE_PROLOGUE,
      build_local_palette as *const () as usize,
   )?;
   let _ = BUILD_PALETTE.set(unsafe { std::mem::transmute::<usize, BuildPalette>(build_palette) });
   if !crate::mana_theme::share_publisher(found.publish, THEME_STATE_SIZE, apply_saved_gradient) {
      let publish = hook(
         found.publish,
         desktop_appearance::PUBLISH_THEME_PROLOGUE,
         publish_local_theme as *const () as usize,
      )?;
      let _ = PUBLISH.set(unsafe { std::mem::transmute::<usize, PublishTheme>(publish) });
   }
   let publish_window = hook(
      found.publish_window,
      desktop_appearance::THEME_PROLOGUE,
      publish_window_theme as *const () as usize,
   )?;
   let _ = PUBLISH_WINDOW
      .set(unsafe { std::mem::transmute::<usize, PublishWindowTheme>(publish_window) });
   let _ = APPLY_GRADIENT
      .set(unsafe { std::mem::transmute::<usize, ApplyGradient>(found.apply_gradient) });
   let set_base = unsafe {
      phoenix_hook::x86::hook_relative_entry(
         image,
         found.set_base,
         desktop_appearance::SET_BASE_THEME_PROLOGUE_LEN,
         set_base_theme as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   let _ = SET_BASE.set(unsafe { std::mem::transmute::<usize, SetBaseTheme>(set_base) });
   let select = hook(
      found.select,
      desktop_appearance::THEME_PROLOGUE,
      select_theme as *const () as usize,
   )?;
   let _ = SELECT.set(unsafe { std::mem::transmute::<usize, SelectTheme>(select) });
   let pick = hook(
      found.pick,
      desktop_appearance::PICK_THEME_PROLOGUE,
      pick_theme as *const () as usize,
   )?;
   let _ = PICK.set(unsafe { std::mem::transmute::<usize, PickTheme>(pick) });
   let apply = unsafe { std::mem::transmute::<usize, ApplyLocalTheme>(found.apply_local) };
   let _ = APPLY_LOCAL.set((found.context, apply));
   let clear = hook(
      found.clear,
      desktop_appearance::CLEAR_THEME_PROLOGUE,
      clear_theme as *const () as usize,
   )?;
   let _ = CLEAR.set(unsafe { std::mem::transmute::<usize, ClearTheme>(clear) });
   let use_local = unsafe {
      phoenix_hook::x86::hook_relative_entry(
         image,
         found.use_local,
         16,
         use_local_theme as *const () as usize,
      )
   }
   .map_err(|err| err.to_string())?;
   let _ = USE_LOCAL.set(unsafe { std::mem::transmute::<usize, UseLocalTheme>(use_local) });
   THEME.store(selected.unwrap_or(usize::MAX), Ordering::Release);
   let _ = THEMES.set(found.gradients);
   log::info!("appearance: installed native theme hooks");
   Ok(())
}

fn selected_gradient() -> Option<&'static Gradient> {
   if ENABLED.load(Ordering::Acquire) {
      return THEMES.get()?.get(THEME.load(Ordering::Acquire));
   }
   None
}

extern "C" fn use_local_theme(host: *const u8) -> bool {
   if ENABLED.load(Ordering::Acquire) && THEMES.get().is_some() {
      return true;
   }
   // SAFETY: forwards the existing theme picker context.
   unsafe { USE_LOCAL.wait()(host) }
}

extern "C" fn select_theme(host: *mut u8, number: u32, event: usize, index: usize, app: *mut u8) {
   remember_theme(number);
   // SAFETY: forwards the native picker's arguments. The local-mode predicate
   // makes Phoenix apply its own preset immediately.
   unsafe { SELECT.wait()(host, number, event, index, app) };
}

fn remember_theme(number: u32) -> bool {
   if ENABLED.load(Ordering::Acquire)
      && let Some((index, gradient)) = THEMES.get().and_then(|themes| {
         themes
            .iter()
            .enumerate()
            .find(|(_, gradient)| gradient.number == number)
      })
   {
      save(|choices| {
         THEME.store(index, Ordering::Release);
         choices.theme = Some(gradient.id.clone());
      });
      return true;
   }
   false
}

extern "C" fn pick_theme(host: *mut u8, event: usize, window: usize, app: *mut u8) {
   // SAFETY: the locator verified the preset field in the native radio closure.
   let number = unsafe { host.add(THEME_PICK_NUMBER).cast::<u32>().read_unaligned() };
   if remember_theme(number) {
      let &(context, apply) = APPLY_LOCAL.wait();
      let first: usize;
      let second: usize;
      // SAFETY: this closure carries the same host context as the original
      // local selector. Phoenix's Rust ABI returns its two words in rax/rdx.
      unsafe {
         std::arch::asm!(
            "sub rsp, 32",
            "call {context}",
            "add rsp, 32",
            context = in(reg) context,
            in("rcx") host,
            lateout("rax") first,
            lateout("rdx") second,
            clobber_abi("win64"),
         );
         apply(number, first, second, app);
      }
      crate::modal::force_redraw();
      return;
   }
   // SAFETY: forwards the native radio action with its original arguments.
   unsafe { PICK.wait()(host, event, window, app) };
}

extern "C" fn clear_theme(host: *mut u8, name: *const u8, len: usize, app: *mut u8) {
   if selected_gradient().is_some() {
      save(|choices| {
         THEME.store(usize::MAX, Ordering::Release);
         choices.theme = None;
      });
   }
   // SAFETY: forwards the existing base-theme selection.
   unsafe { CLEAR.wait()(host, name, len, app) };
}

const unsafe fn write_local_theme(state: *mut u8, gradient: &Gradient) {
   // SAFETY: the caller owns a native state of the size checked by the
   // locator. Only the gradient and base fields are replaced.
   unsafe {
      state
         .add(THEME_STATE_GRADIENT)
         .copy_from_nonoverlapping(gradient.data.as_ptr(), gradient.data.len());
      state.add(THEME_STATE_BASE).write(gradient.base);
   }
}

extern "C" fn build_local_palette(out: *mut u8, state: *const u8) -> *mut u8 {
   let original = BUILD_PALETTE.wait();
   let Some(gradient) = selected_gradient() else {
      // SAFETY: forwards the palette builder's return slot and state.
      return unsafe { original(out, state) };
   };
   // SAFETY: the palette builder borrows the 0xC0-byte theme state. The
   // temporary byte copy preserves padding and borrows the same references.
   unsafe {
      let mut local = MaybeUninit::<[u128; THEME_STATE_SIZE / size_of::<u128>()]>::uninit();
      let local = local.as_mut_ptr().cast::<u8>();
      local.copy_from_nonoverlapping(state, THEME_STATE_SIZE);
      write_local_theme(local, gradient);
      original(out, local)
   }
}

extern "C" fn publish_local_theme(app: *mut u8, state: *mut u8) {
   let original = PUBLISH.wait();
   // SAFETY: the publisher takes ownership of a mutable, caller-provided
   // native theme state. Its other fields keep their original ownership.
   unsafe {
      apply_saved_gradient(state);
      original(app, state);
   }
}

unsafe fn apply_saved_gradient(state: *mut u8) {
   if let Some(gradient) = selected_gradient() {
      // SAFETY: the caller supplies a mutable native theme state verified by the locator.
      unsafe { write_local_theme(state, gradient) };
   }
}

extern "C" fn publish_window_theme(window: usize, state: *mut u8, app: *mut u8) {
   // Phoenix gives the window theme precedence over the global theme as soon
   // as it loads that window's preferences.
   // SAFETY: the window publisher consumes the same theme state as the global publisher.
   unsafe {
      apply_saved_gradient(state);
      PUBLISH_WINDOW.wait()(window, state, app);
   }
}

extern "C" fn set_base_theme(mode: u32, app: *mut u8) {
   // The base setter builds a solid palette before publishing. Use the native
   // gradient setter so Settings gets the gradient palette on its first render.
   // SAFETY: both setters run with the same native app context.
   unsafe {
      if let Some(gradient) = selected_gradient() {
         APPLY_GRADIENT.wait()(gradient.data.as_ptr(), app);
      } else {
         SET_BASE.wait()(mode, app);
      }
   }
}

extern "C" fn resolve_theme(
   out: *mut u8,
   settings: *const u8,
   vtable: *const u8,
   fallback_theme: u8,
   system_theme: u8,
) -> *mut u8 {
   let original = RESOLVE.wait();
   // SAFETY: forwards the resolver's arguments with the original ABI.
   let result = unsafe { original(out, settings, vtable, fallback_theme, system_theme) };
   if let Some(gradient) = selected_gradient() {
      // SAFETY: the original initialized the gradient and base mode in this
      // output. The preset's referenced data is static in the mapped image.
      unsafe {
         out.copy_from_nonoverlapping(gradient.data.as_ptr(), gradient.data.len());
         *out.add(gradient.data.len()) = gradient.base;
      }
   }
   result
}

pub fn enable(plugin: &str) {
   if plugin == PLUGIN && CHOICES.get().is_some() {
      ENABLED.store(true, Ordering::Release);
      let icon = choices().icon.clone();
      if let Some(icon) = icon {
         icons::select(PLUGIN, &icon);
      }
   }
}

pub fn disable(plugin: &str) {
   if plugin == PLUGIN {
      ENABLED.store(false, Ordering::Release);
      icons::select(PLUGIN, "");
   }
}

#[cfg(test)]
mod tests {
   use super::*;
   use phoenix_sigs::desktop_appearance::GRADIENT_SIZE;

   #[test]
   fn theme_override_preserves_other_appearance_fields() {
      let mut state = [0xAA; THEME_STATE_SIZE];
      state[THEME_STATE_GRADIENT + 0x60] = 2;
      let mut gradient = Gradient {
         id: String::new(),
         label: String::new(),
         data: [0xBB; GRADIENT_SIZE],
         base: 1,
         number: 0,
      };
      gradient.data[0x60] = 0;

      // SAFETY: state is a full native theme buffer.
      unsafe { write_local_theme(state.as_mut_ptr(), &gradient) };

      let end = THEME_STATE_GRADIENT + GRADIENT_SIZE;
      assert_eq!(&state[THEME_STATE_GRADIENT..end], &gradient.data);
      assert_eq!(state[THEME_STATE_BASE], gradient.base);
      assert_eq!(state[..THEME_STATE_GRADIENT], [0xAA; THEME_STATE_GRADIENT]);
      assert!(
         state[end..THEME_STATE_BASE]
            .iter()
            .all(|&value| value == 0xAA)
      );
      assert!(
         state[THEME_STATE_BASE + 1..]
            .iter()
            .all(|&value| value == 0xAA)
      );
   }
}
