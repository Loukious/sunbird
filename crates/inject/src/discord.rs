use std::{
   fs,
   path::{
      Path,
      PathBuf,
   },
};

pub const CLIENTS: [&str; 4] = [
   "Discord.exe",
   "DiscordDevelopment.exe",
   "DiscordCanary.exe",
   "DiscordPTB.exe",
];

#[derive(serde::Deserialize)]
struct Packaging {
   runtime_executable: String,
}

pub fn client(app: &Path) -> Option<PathBuf> {
   let packaged = fs::read(app.join("discord-packaging.json"))
      .ok()
      .and_then(|json| serde_json::from_slice::<Packaging>(&json).ok());
   // Packages can leave the previous executable behind after changing channels.
   let named = packaged.as_ref().and_then(|package| {
      CLIENTS
         .into_iter()
         .find(|name| name.eq_ignore_ascii_case(&package.runtime_executable))
   });
   named
      .into_iter()
      .chain(CLIENTS)
      .map(|name| app.join(name))
      .find(|exe| exe.is_file())
}
