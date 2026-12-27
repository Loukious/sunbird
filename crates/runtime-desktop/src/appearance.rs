//! Local gradients and window icons backed by Desktop Phoenix's appearance
//! catalog.

mod icons;

use std::{
   mem::MaybeUninit,
   path::{
      Path,
      PathBuf,
   },
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicUsize,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;
use phoenix_runtime::Chosen;
use phoenix_sigs::desktop_appearance::{
   self,
   CHANGE_HAS_PRESET,
   CHANGE_PRESET,
   CHANGE_SYSTEM,
   GRADIENT_NUMBER,
   GRADIENT_TAG,
   Gradient,
   THEME_STATE_BASE,
   THEME_STATE_GRADIENT,
   THEME_STATE_SIZE,
};

const PLUGIN: &str = "fakenitro";

type ResolveTheme = unsafe extern "C" fn(*mut u8, *const u8, *const u8, u8, u8) -> *mut u8;
type BuildPalette = unsafe extern "C" fn(*mut u8, *const u8) -> *mut u8;
type ClearGradient = unsafe extern "C" fn(usize, usize, *mut u8);
type ApplyGradient = unsafe extern "C" fn(*const u8, *mut u8);
type CommitLocalTheme = unsafe extern "C" fn(*const u8, usize, usize, *mut u8);
type SaveAccount = unsafe extern "C" fn(
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
) -> usize;
type EditAccount = unsafe extern "C" fn(
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
) -> usize;

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Choices {
   theme: Option<String>,
   icon:  Option<String>,
}

static RESOLVE: OnceLock<ResolveTheme> = OnceLock::new();
static BUILD_PALETTE: OnceLock<BuildPalette> = OnceLock::new();
static CLEAR: OnceLock<ClearGradient> = OnceLock::new();
static APPLY: OnceLock<ApplyGradient> = OnceLock::new();
static COMMIT_LOCAL: OnceLock<CommitLocalTheme> = OnceLock::new();
static SAVE_ACCOUNT: OnceLock<SaveAccount> = OnceLock::new();
static EDIT_ACCOUNT: OnceLock<EditAccount> = OnceLock::new();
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
      .unwrap_or_else(|| {
         Choices {
            theme: legacy_choice(home, "clientTheme"),
            icon:  legacy_choice(home, "appIcon"),
         }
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
   crate::health::record(
      "app_icons",
      crate::health::Kind::Feature,
      icons::install(image),
   );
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
   if !crate::mana_theme::share_publisher(found.publish, THEME_STATE_SIZE, apply_saved_gradient) {
      return Err("ManaTheme publishers unavailable".into());
   }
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
      desktop_appearance::THEME_PROLOGUE,
      build_local_palette as *const () as usize,
   )?;
   let _ = BUILD_PALETTE.set(unsafe { std::mem::transmute::<usize, BuildPalette>(build_palette) });
   let apply = hook(
      found.apply,
      desktop_appearance::THEME_PROLOGUE,
      apply_gradient as *const () as usize,
   )?;
   let _ = APPLY.set(unsafe { std::mem::transmute::<usize, ApplyGradient>(apply) });
   let clear = hook(
      found.clear,
      desktop_appearance::CLEAR_PROLOGUE,
      clear_gradient as *const () as usize,
   )?;
   let _ = CLEAR.set(unsafe { std::mem::transmute::<usize, ClearGradient>(clear) });
   let commit = hook(
      found.commit_local,
      desktop_appearance::COMMIT_PROLOGUE,
      commit_local_theme as *const () as usize,
   )?;
   let _ = COMMIT_LOCAL.set(unsafe { std::mem::transmute::<usize, CommitLocalTheme>(commit) });
   let save_account = hook(
      found.save_account,
      desktop_appearance::THEME_PROLOGUE,
      save_account_theme as *const () as usize,
   )?;
   let _ = SAVE_ACCOUNT.set(unsafe { std::mem::transmute::<usize, SaveAccount>(save_account) });
   let edit_account = hook(
      found.edit_account,
      desktop_appearance::THEME_PROLOGUE,
      edit_account_theme as *const () as usize,
   )?;
   let _ = EDIT_ACCOUNT.set(unsafe { std::mem::transmute::<usize, EditAccount>(edit_account) });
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

fn remember_theme(number: u32) {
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
   }
}

extern "C" fn commit_local_theme(gradient: *const u8, first: usize, second: usize, app: *mut u8) {
   // SAFETY: this call borrows the verified preset record. None initializes
   // only its tag.
   unsafe {
      if gradient.add(GRADIENT_TAG).read() == 2 {
         forget_theme();
      } else {
         remember_theme(gradient.add(GRADIENT_NUMBER).cast::<u32>().read_unaligned());
      }
      COMMIT_LOCAL.wait()(gradient, first, second, app);
   }
}

fn forget_theme() {
   if let Some(gradient) = selected_gradient() {
      log::info!("appearance: a new pick replaces the saved {}", gradient.id);
      save(|choices| {
         THEME.store(usize::MAX, Ordering::Release);
         choices.theme = None;
      });
   }
}

/// Keeps what a picker saves to the account. The server drops a preset from an
/// account without Nitro moments later, so only the copy here lasts.
fn follow_pick(preset: Option<u32>) {
   match preset {
      Some(number) => remember_theme(number),
      None => forget_theme(),
   }
}

/// The preset a change to the account's theme picks.
///
/// # Safety
///
/// `change` is the argument of `edit_account`.
unsafe fn changed_preset(change: *const u8) -> Option<u32> {
   // SAFETY: the locator checked that the function reads these same fields.
   unsafe {
      (change.cast::<u64>().read_unaligned() != CHANGE_SYSTEM
         && change
            .add(CHANGE_HAS_PRESET)
            .cast::<u32>()
            .read_unaligned()
            == 1)
         .then(|| change.add(CHANGE_PRESET).cast::<u32>().read_unaligned())
   }
}

/// A base theme with an optional preset, both passed as 32-bit values.
extern "C" fn save_account_theme(
   kind: usize,
   name: usize,
   len: usize,
   has_preset: usize,
   preset: usize,
   source: usize,
   source_len: usize,
   store: usize,
   vtable: usize,
   app: usize,
) -> usize {
   #[expect(
      clippy::cast_possible_truncation,
      reason = "the upper halves are not part of the arguments"
   )]
   follow_pick((has_preset as u32 == 1).then_some(preset as u32));
   // SAFETY: forwards every argument as it came.
   unsafe {
      SAVE_ACCOUNT.wait()(
         kind, name, len, has_preset, preset, source, source_len, store, vtable, app,
      )
   }
}

/// As [`save_account_theme`], for a change to the theme the account has.
extern "C" fn edit_account_theme(
   change: usize,
   source: usize,
   source_len: usize,
   store: usize,
   vtable: usize,
   then: usize,
   then_a: usize,
   then_b: usize,
   app: usize,
) -> usize {
   // SAFETY: the change is borrowed for this call, whose arguments go on as
   // they came.
   unsafe {
      follow_pick(changed_preset(change as *const u8));
      EDIT_ACCOUNT.wait()(change, source, source_len, store, vtable, then, then_a, then_b, app)
   }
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

/// Discord drops the gradient this way when the server does. The saved one goes
/// back on with its colors, which the panels in Settings draw with.
extern "C" fn clear_gradient(kind: usize, base: usize, theme: *mut u8) {
   // SAFETY: the original leaves a complete theme the caller owns, which
   // applying a gradient changes in place.
   unsafe {
      CLEAR.wait()(kind, base, theme);
      if let Some(gradient) = selected_gradient() {
         APPLY.wait()(gradient.data.as_ptr(), theme);
      }
   }
}

extern "C" fn apply_gradient(gradient: *const u8, theme: *mut u8) {
   let gradient = selected_gradient().map_or(gradient, |saved| saved.data.as_ptr());
   // SAFETY: a saved gradient has the layout of the one passed, which the
   // original only reads.
   unsafe { APPLY.wait()(gradient, theme) };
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

unsafe fn apply_saved_gradient(state: *mut u8) {
   if let Some(gradient) = selected_gradient() {
      // SAFETY: the caller supplies a mutable native theme state verified by
      // the locator.
      unsafe { write_local_theme(state, gradient) };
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
         // The new resolver distinguishes a preset from a custom theme.
         *out.add(gradient.data.len() + 1) = 0;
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
   use phoenix_sigs::desktop_appearance::GRADIENT_SIZE;

   use super::*;

   #[test]
   fn a_change_gives_its_preset() {
      let change = |first: u64, has: u32, preset: u32| {
         let mut change = [0_u8; 0x40];
         change[..8].copy_from_slice(&first.to_le_bytes());
         change[CHANGE_HAS_PRESET..][..4].copy_from_slice(&has.to_le_bytes());
         change[CHANGE_PRESET..][..4].copy_from_slice(&preset.to_le_bytes());
         // SAFETY: the buffer holds every field read.
         unsafe { changed_preset(change.as_ptr()) }
      };
      assert_eq!(change(4, 1, 11), Some(11));
      assert_eq!(change(u64::MAX, 1, 11), Some(11));
      assert_eq!(change(4, 0, 11), None);
      assert_eq!(change(CHANGE_SYSTEM, 1, 11), None);
   }

   #[test]
   fn theme_override_preserves_other_appearance_fields() {
      let mut state = [0xAA; THEME_STATE_SIZE];
      state[THEME_STATE_GRADIENT + 0x60] = 2;
      let mut gradient = Gradient {
         id:     String::new(),
         label:  String::new(),
         data:   [0xBB; GRADIENT_SIZE],
         base:   1,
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
