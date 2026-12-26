// The runtime reads this choice before Discord starts (`runtime-desktop/src/api_origin.rs`).
phoenix.settings.define({
  server: {
    type: "select",
    title: "API server",
    description: "Used after a restart. The gateway, voice servers and media still use Discord's usual hosts.",
    default: "canary",
    options: [
      { value: "canary", label: "Canary (canary.discord.com)" },
      { value: "ptb", label: "PTB (ptb.discord.com)" },
    ],
  },
});
