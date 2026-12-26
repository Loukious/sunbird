//! Where Desktop Phoenix picks its web and API host from its release channel.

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
   one,
};

/// The host of each release channel, by the channel's number.
const HOSTS: [&[u8]; 3] = [
   b"https://discord.com",
   b"https://ptb.discord.com",
   b"https://canary.discord.com",
];
// Reads the host's length from a byte table and its text from an offset table.
const PICK: Pattern =
   Pattern::new("0F B6 C2 48 8D 0D ?? ?? ?? ?? 0F B6 3C ?? 48 8D 1D ?? ?? ?? ?? 4C 63 24 83");

/// `endpoints(out, channel: u8) -> out`, which builds the production
/// endpoints of a release channel.
pub fn endpoints(image: &Image<'_>) -> Found<usize> {
   if Abi::of(image) != Abi::Win64 {
      return Err("API hosts are only mapped on Windows".into());
   }
   let sites = image
      .scan(PICK)
      .into_iter()
      .filter(|&site| lists_hosts(image, site) == Some(true))
      .collect::<Vec<_>>();
   let site = one("API host table", &sites)?;
   image
      .function_containing(site)
      .ok_or_else(|| "missing API endpoints entry".to_owned())
}

fn lists_hosts(image: &Image<'_>, site: usize) -> Option<bool> {
   let table = |at| disasm(image.read(at, 7)?, at, 1).first()?.target;
   let lengths = image.read(table(site + 3)?, HOSTS.len())?;
   let texts = table(site + 14)?;
   Some(HOSTS.iter().enumerate().all(|(channel, host)| {
      usize::from(lengths[channel]) == host.len()
         && image
            .read_u32(texts + channel * 4)
            .map(|offset| texts.wrapping_add_signed(offset.cast_signed() as isize))
            .and_then(|text| image.read(text, host.len()))
            == Some(*host)
   }))
}
