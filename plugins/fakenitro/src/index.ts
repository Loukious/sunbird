// @description Sends restricted custom emojis, renders emoji links and GIFs inline, and keeps Desktop Phoenix appearance choices local
// @version 0.8.0
// @author mantikafasi

import { account, byName, channels, emojis, hasEmojiRole, ownsGuild, refresh, updateEmojis, type Emoji } from "./emoji-cache";
import { CODE, MARKDOWN_LINK, createRenderer } from "./render";

const { gateway } = phoenix;
const streamQuality = phoenix.streamQuality;

const settings = phoenix.settings.define({
  enableEmojiBypass: {
    type: "switch",
    title: "Send fake emojis",
    description: "Send custom emojis as links when they cannot be used natively",
    default: true,
    onChange: (enabled) => setPicker(enabled),
  },
  emojiSize: {
    type: "select",
    title: "Emoji size",
    options: ["48", "32", "64", "96", "128", "160", "256", "512", "1024"].map((value) => ({ value })),
  },
  useHyperLinks: {
    type: "switch",
    title: "Hide links behind the name",
    description: "Send [name](link) instead of the bare link",
    default: true,
  },
  hyperLinkText: {
    type: "text",
    title: "Link text",
    description: "{{NAME}} is replaced with the emoji's name",
    default: "{{NAME}}",
  },
  renderFakeEmojis: {
    type: "switch",
    title: "Render fake emojis",
    description: "Display fake Nitro emoji links as real custom emojis",
    default: true,
  },
  transformCompoundSentence: {
    type: "switch",
    title: "Render emojis alongside text",
    description: "Also render fake emojis in messages that contain other content",
    default: true,
  },
  renderFakeGifs: {
    type: "switch",
    title: "Render fake GIFs",
    description: "Display hyperlinked GIFs as clean native GIF embeds",
    default: true,
  },
  renderOwnMessages: {
    type: "switch",
    title: "Include your own messages",
    description: "Also render fake emojis and GIFs in your own messages",
    default: false,
  },
  forceFake: {
    type: "switch",
    title: "Always spoof emojis",
    description: "Send external and animated emojis as links even when you have Nitro",
    default: false,
  },
  disableEmbedPermissionCheck: {
    type: "switch",
    title: "Skip missing embed permission warning",
    description: "Send emoji links without a warning in channels that cannot embed links",
    default: false,
  },
  ...(streamQuality && {
    enableStreamQualityBypass: {
      type: "switch",
      title: "Additional streaming presets",
      description: "Show more resolution and frame rate choices supported by Desktop Phoenix",
      default: true,
      onChange: (enabled: boolean) => streamQuality.setAdditionalPresets(enabled),
    },
  }),
});

if (streamQuality) streamQuality.setAdditionalPresets(settings.enableStreamQualityBypass ?? true);

if (gateway.guildCreate) {
  phoenix.on(gateway.guildCreate, (guild) => {
    if (guild.emojis) updateEmojis(guild.id, guild.emojis);
    void refresh();
  });
}
if (gateway.guildEmojisUpdate) {
  phoenix.on(gateway.guildEmojisUpdate, (update) => updateEmojis(update.guild_id, update.emojis));
}
if (gateway.userUpdate) {
  phoenix.on(gateway.userUpdate, (user) => {
    if (user.id === account.id && user.premium_type !== undefined) account.tier = user.premium_type;
    void refresh(true);
  });
}
if (gateway.ready) phoenix.on(gateway.ready, () => { void refresh(true); });
const supplements = gateway.readySupplemental;
if (supplements && typeof supplements !== "function") phoenix.on(supplements, () => { void refresh(true); });
void refresh();

const usable = (emoji: Emoji, channelId: string) => {
  const role = hasEmojiRole(emoji);
  if (!emoji.available || (emoji.roles.length && !role && !ownsGuild(emoji.guild))) return false;
  const channel = channels.get(channelId);
  const local = emoji.guild === channel?.guild;
  if (local && !emoji.animated) return true;
  if (settings.forceFake || ((account.tier ?? 1) === 0 && !(emoji.managed && role))) return false;
  return local || channel?.externalEmojis !== false;
};

const shortcodeEmoji = (name: string, channelId: string) => {
  const candidates = byName.get(name) ?? [];
  const guild = channels.get(channelId)?.guild;
  return candidates.find((item) => item.guild === guild && usable(item, channelId)) ??
    candidates.find((item) => usable(item, channelId)) ??
    candidates.find((item) => item.available) ?? candidates[0];
};

const token = (emoji: Emoji) => `<${emoji.animated ? "a" : ""}:${emoji.name}:${emoji.id}>`;

const link = (emoji: Emoji) => {
  const url = `https://cdn.discordapp.com/emojis/${emoji.id}.${emoji.animated ? "gif" : "webp"}?size=${settings.emojiSize}&name=${encodeURIComponent(emoji.name)}&lossless=true`;
  if (!settings.useHyperLinks) return url;
  const label = settings.hyperLinkText
    .replaceAll("{{NAME}}", emoji.name)
    .replace(/[\\[\]]/g, "\\$&")
    .replace(/[\r\n]+/g, " ");
  return `[${label}](${url})`;
};

let removePicker: Phoenix.Remover | undefined;
function setPicker(enabled: boolean) {
  if (!enabled) {
    removePicker?.();
    removePicker = undefined;
    return;
  }
  removePicker ??= phoenix.messages.onEmojiPick((id, ctx) => {
    void refresh();
    const emoji = emojis.get(id);
    if (!settings.enableEmojiBypass || !emoji || !ctx.channelId ||
        (ctx.currentUserId && ctx.currentUserId !== account.id) || usable(emoji, ctx.channelId)) return;
    // Carry the selected ID through the composer even when several emojis share its name.
    return `${token(emoji)} `;
  });
}
setPicker(settings.enableEmojiBypass);

// Leave code, URLs and existing markdown links intact when searching for shortcodes.
const LITERAL = new RegExp(`${CODE.source}|${MARKDOWN_LINK.source}|https?:\\/\\/[^\\s<>]+`, "gi");
const EMOJI_TOKEN = /(?<!\\)<a?:\w+:(\d+)>|(?<![\\<\w]):(\w+):(?![\w])/g;

const rewrite = (content: string, channelId: string) => {
  let spoofed = false;
  let lastLinkEnd = -1;
  let start = 0;
  const rewritePart = (part: string) => part.replace(EMOJI_TOKEN, (match, id: string | undefined, name: string, offset: number) => {
    const emoji = id ? emojis.get(id) : shortcodeEmoji(name, channelId);
    if (!emoji) return match;
    if (usable(emoji, channelId)) return id ? match : token(emoji);

    const index = start + offset;
    const end = index + match.length;
    const before = index > 0 && index !== lastLinkEnd && !/\s/.test(content[index - 1]) ? " " : "";
    const after = end < content.length && !/\s/.test(content[end]) ? " " : "";
    lastLinkEnd = end;
    spoofed = true;
    return before + link(emoji) + after;
  });

  let text = "";
  for (const literal of content.matchAll(LITERAL)) {
    text += rewritePart(content.slice(start, literal.index)) + literal[0];
    start = literal.index + literal[0].length;
  }
  text += rewritePart(content.slice(start));
  return { text, spoofed };
};

const MESSAGE_PATH = /^\/channels\/(\d+)\/messages(?:\/(\d+))?$/;
const { transformMessage, transformResponse, restoreEdit } = createRenderer(settings);
const beforeSend = (req: Phoenix.InterceptedRequest): Phoenix.RequestHookResult => {
  const match = MESSAGE_PATH.exec(req.path.split(/[?#]/, 1)[0]);
  if (!match || Boolean(match[2]) !== (req.method.toUpperCase() === "PATCH")) return;
  const channelId = match[1];
  const body = req.json<Phoenix.SendPayload>();
  if (typeof body?.content !== "string") return;
  const original = match[2] ? restoreEdit(match[2], body.content) : body.content;
  if (!settings.enableEmojiBypass || !original.includes(":")) {
    return original === body.content ? undefined : { body: { ...body, content: original } };
  }
  void refresh();
  const { text, spoofed } = account.id ? rewrite(original, channelId) : { text: original, spoofed: false };
  if (text === body.content) return;
  if (spoofed && !settings.disableEmbedPermissionCheck && channels.get(channelId)?.embedLinks === false) {
    phoenix.ui.toast("Links cannot embed in this channel. Your fake emojis will appear as links.");
  }
  return { body: { ...body, content: text } };
};

phoenix.discord.onRequest({ method: "POST", pathPrefix: "/channels/", pathSuffix: "/messages" }, beforeSend);
phoenix.discord.onRequest({ method: "PATCH", pathPrefix: "/channels/", pathIncludes: "/messages/" }, beforeSend);

for (const event of [gateway.messageCreate, gateway.messageUpdate]) {
  if (event) phoenix.hook(event, { before: transformMessage });
}
for (const [pathPrefix, pathSuffix] of [
  ["/channels/", "/messages"],
  ["/channels/", "/pins"],
  ["/channels/", "/messages/search"],
  ["/guilds/", "/messages/search"],
] as const) {
  phoenix.discord.onResponse({ method: "GET", pathPrefix, pathSuffix }, transformResponse);
}
phoenix.discord.onResponse({ method: "POST", pathPrefix: "/channels/", pathSuffix: "/messages" }, transformResponse);
for (const method of ["GET", "PATCH"]) {
  phoenix.discord.onResponse({ method, pathPrefix: "/channels/", pathIncludes: "/messages/" }, (res) => {
    if (MESSAGE_PATH.exec(res.path.split(/[?#]/, 1)[0])?.[2]) return transformResponse(res);
  });
}
