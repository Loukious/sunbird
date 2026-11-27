//! The desktop share of the `phoenix` object: `phoenix.ui` and message
//! accessories, and `phoenix.native` for the console.

pub mod native;
pub mod ui;

#[cfg(windows)] use std::collections::HashSet;
use std::{
   cell::RefCell,
   collections::HashMap,
};

#[cfg(windows)] use rquickjs::Object;
use rquickjs::{
   Ctx,
   Function,
   JsLifetime,
};

#[cfg(target_arch = "x86_64")]
use crate::counts::{
   self,
   Count,
};
use crate::{
   accessories,
   composer,
   context_menu,
   double_click,
   emoji,
   js::ui::{
      DesktopAccessory,
      DesktopAction,
      DesktopMember,
   },
   members::Place,
};

/// What plugins registered with the desktop UI, kept in the runtime's userdata
/// next to the core's registry.
#[derive(Default)]
pub struct Desktop<'js> {
   /// `phoenix.ui.addMessageAccessory` callbacks.
   pub accessories:   RefCell<Vec<DesktopAccessory<'js>>>,
   /// `phoenix.ui.addMemberDecoration` callbacks.
   pub members:       RefCell<Vec<DesktopMember<'js>>>,
   /// `phoenix.ui.addMessageHeaderDecoration` callbacks.
   pub headers:       RefCell<Vec<DesktopMember<'js>>>,
   /// `phoenix.ui.addMessageAction` callbacks.
   pub actions:       RefCell<Vec<DesktopAction<'js>>>,
   /// Active `phoenix.ui.openPage` button callbacks, keyed by button ID.
   pub page_buttons:  RefCell<HashMap<u64, (u64, String, Function<'js>)>>,
   /// `phoenix.messages.onEmojiPick` handlers by id and plugin. Desktop has
   /// no picker presses to give them, only the unlock they turn on.
   pub emoji_pickers: RefCell<Vec<(u64, String)>>,
   #[cfg(windows)]
   stream_quality:    RefCell<HashSet<String>>,
   /// `phoenix.ui.onEvent("rowDoubleTap")` handlers by id and plugin.
   pub double_taps:   RefCell<Vec<(u64, String, Function<'js>)>>,
   /// `phoenix.ui.hide` holds by id and plugin.
   pub hides:         RefCell<Vec<(u64, String)>>,
   /// `phoenix.ui.hideCount` holds by id and plugin.
   #[cfg(target_arch = "x86_64")]
   pub hidden_counts: RefCell<Vec<(u64, String, Count)>>,
}

impl<'js> Desktop<'js> {
   /// The decorations `place` draws.
   pub const fn decorations(&self, place: Place) -> &RefCell<Vec<DesktopMember<'js>>> {
      match place {
         Place::Members => &self.members,
         Place::Headers => &self.headers,
      }
   }
}

// SAFETY: every field is bound to 'js, and Changed swaps exactly that lifetime.
unsafe impl<'js> JsLifetime<'js> for Desktop<'js> {
   type Changed<'to> = Desktop<'to>;
}

#[cfg(windows)]
pub fn stream_quality<'js>(
   ctx: &Ctx<'js>,
   plugin: &str,
   api: &Object<'js>,
) -> rquickjs::Result<()> {
   if !crate::stream_quality::available() {
      return Ok(());
   }
   let owner = plugin.to_owned();
   let quality = Object::new(ctx.clone())?;
   quality.set(
      "setAdditionalPresets",
      Function::new(ctx.clone(), move |ctx: Ctx<'js>, enabled: bool| {
         if let Some(registry) = ctx.userdata::<Desktop<'_>>() {
            let mut owners = registry.stream_quality.borrow_mut();
            if enabled {
               owners.insert(owner.clone());
            } else {
               owners.remove(&owner);
            }
            crate::stream_quality::unlock(!owners.is_empty());
         }
      })?,
   )?;
   api.set("streamQuality", quality)
}

#[cfg(windows)]
pub fn screenshare<'js>(ctx: &Ctx<'js>, plugin: &str, api: &Object<'js>) -> rquickjs::Result<()> {
   use crate::stream_quality as stream;

   if plugin != "better-screenshare" {
      return Ok(());
   }
   let video = stream::video_available();
   let frame_drop = stream::frame_drop_available();
   let pacer = stream::pacer_available();
   let audio = crate::stream_audio::available();
   if !(video || frame_drop || pacer || audio) {
      return Ok(());
   }
   let screen = Object::new(ctx.clone())?;
   screen.set("videoQuality", video)?;
   screen.set(
      "configure",
      Function::new(ctx.clone(), stream::configure_video)?,
   )?;
   if stream::encoder_available() {
      screen.set(
         "configureEncoder",
         Function::new(ctx.clone(), stream::configure_encoder)?,
      )?;
   }
   if stream::keyframe_available() {
      screen.set(
         "setKeyframeIntervalMs",
         Function::new(ctx.clone(), stream::set_keyframe_interval)?,
      )?;
   }
   if audio {
      screen.set(
         "configureAudio",
         Function::new(ctx.clone(), |kbps: u32, channels: String| {
            crate::stream_audio::configure(kbps, &channels)
         })?,
      )?;
   }
   if frame_drop {
      screen.set(
         "setFrameDropBypass",
         Function::new(ctx.clone(), stream::set_frame_drop)?,
      )?;
   }
   if pacer {
      screen.set(
         "setPacerDrainMbps",
         Function::new(ctx.clone(), stream::set_pacer_drain)?,
      )?;
   }
   api.set("screenshare", screen)
}

#[cfg(windows)]
pub fn voice_quality<'js>(ctx: &Ctx<'js>, plugin: &str, api: &Object<'js>) -> rquickjs::Result<()> {
   use crate::voice_quality::CaptureChannels;
   if plugin != "voice-quality" {
      return Ok(());
   }
   let controls = crate::voice_quality::controls();
   let quality = Object::new(ctx.clone())?;
   quality.set("bitrate", controls.bitrate)?;
   quality.set(
      "channels",
      controls.channels != CaptureChannels::Unavailable,
   )?;
   quality.set(
      "forceStereo",
      controls.channels == CaptureChannels::MonoAndStereo,
   )?;
   quality.set("sampleRate", controls.sample_rate)?;
   if crate::voice_quality::high_pass_available() {
      quality.set(
         "setHighPassBypass",
         Function::new(ctx.clone(), crate::voice_quality::set_high_pass)?,
      )?;
   }
   if crate::voice_quality::microphone_gain_available() {
      quality.set(
         "setMicrophoneGain",
         Function::new(ctx.clone(), crate::voice_quality::set_microphone_gain)?,
      )?;
   }
   quality.set(
      "configure",
      Function::new(
         ctx.clone(),
         |kbps: u32, channels: String, sample_rate: bool| {
            crate::voice_quality::configure(kbps, &channels, sample_rate)
         },
      )?,
   )?;
   api.set("voiceQuality", quality)
}

/// Drops the accessories, member decorations, context menu actions, open page
/// callbacks, emoji pick handlers and hidden counts `name` registered and
/// redraws Discord without them.
pub fn unload(ctx: &Ctx<'_>, name: &str) {
   let Some(registry) = ctx.userdata::<Desktop<'_>>() else {
      return;
   };
   #[cfg(windows)]
   {
      if name == "better-screenshare" {
         crate::stream_quality::reset_video();
         crate::stream_quality::configure_encoder(0, 0);
         crate::stream_quality::set_keyframe_interval(0);
         crate::stream_audio::reset();
         crate::stream_quality::set_frame_drop(false);
         crate::stream_quality::set_pacer_drain(0);
      }
      if name == "voice-quality" {
         crate::voice_quality::reset();
      }
      let mut owners = registry.stream_quality.borrow_mut();
      if owners.remove(name) {
         crate::stream_quality::unlock(!owners.is_empty());
      }
   }
   let mut list = registry.accessories.borrow_mut();
   let before = list.len();
   list.retain(|entry| entry.plugin != name);
   if list.len() != before {
      accessories::set_active_count(list.len());
      accessories::clear_cache();
      accessories::invalidate_discord_windows();
   }
   drop(list);

   for place in [Place::Members, Place::Headers] {
      let mut decorations = registry.decorations(place).borrow_mut();
      let before = decorations.len();
      decorations.retain(|entry| entry.plugin != name);
      if decorations.len() != before {
         place.decorations().set_active_count(decorations.len());
         place.decorations().clear_cache();
         accessories::invalidate_discord_windows();
      }
   }

   let mut actions = registry.actions.borrow_mut();
   let before_actions = actions.len();
   actions.retain(|entry| entry.plugin != name);
   if actions.len() != before_actions {
      let meta = actions.iter().map(DesktopAction::meta).collect();
      context_menu::sync_actions(meta);
   }
   drop(actions);

   registry
      .page_buttons
      .borrow_mut()
      .retain(|_, (_, plugin, _)| plugin != name);

   let mut pickers = registry.emoji_pickers.borrow_mut();
   pickers.retain(|(_, plugin)| plugin != name);
   emoji::unlock(!pickers.is_empty());
   drop(pickers);

   let mut taps = registry.double_taps.borrow_mut();
   taps.retain(|(_, plugin, _)| plugin != name);
   double_click::set_active(!taps.is_empty());
   drop(taps);

   registry.hides.borrow_mut().retain(|(_, plugin)| {
      let held = plugin == name;
      if held {
         composer::hide_gift(false);
      }
      !held
   });

   #[cfg(target_arch = "x86_64")]
   {
      let mut hidden = registry.hidden_counts.borrow_mut();
      hidden.retain(|(_, plugin, _)| plugin != name);
      counts::hide(hidden.iter().map(|&(.., count)| count));
   }
}
