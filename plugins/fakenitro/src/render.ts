import { account, emojis } from "./emoji-cache";

interface RenderSettings {
  readonly renderFakeEmojis: boolean;
  readonly transformCompoundSentence: boolean;
  readonly renderFakeGifs: boolean;
  readonly renderOwnMessages: boolean;
}

type Message = {
  id?: string;
  author?: { id?: string };
  content?: string;
  embeds?: Phoenix.Embed[];
  referenced_message?: Message | null;
  message_snapshots?: { message?: Message }[];
};

export const CODE = /(`{3,}[\s\S]*?(?:`{3,}|$)|`{2}[^\n]*?`{2}|`[^`\n]*`)/g;
export const MARKDOWN_LINK = /!?\[((?:\\.|[^\]\\\n])*)\]\((https?:\/\/[^\s)<>]+)\)/gi;
const CDN_ASSET = /^https?:\/\/(?:cdn\.discordapp\.com|media\.discordapp\.net)\/emojis\/(\d{15,22})\.(png|jpe?g|webp|gif)(?:[?#][^\s)<>]*)?$/i;
// Match complete ordinary links too so a fake emoji URL inside another link isn't changed.
const LINK = new RegExp(`${MARKDOWN_LINK.source}|(?<![<(\\[\\\\])https?:\\/\\/[^\\s)<>\\]]+`, "gi");
const GIF_URL = /^https?:\/\/(?:(?:www\.)?(?:tenor\.com\/view\/|giphy\.com\/gifs\/|klipy\.com\/gifs\/)|(?:media\d*|c|i)\.tenor\.com\/|(?:media\d*|i)\.giphy\.com\/|static\.klipy\.com\/|[^\s?#]+\.gif(?:[?#]|$))/i;
const DISCORD_ASSET = /^https?:\/\/(?:cdn\.discordapp\.com|media\.discordapp\.net)\/(?:emojis|stickers)\//i;
const INVISIBLE_LABEL = /^[\s\u200b-\u200f\u2060\u2800\ufeff._-]*$/;

const isGifLink = (url: string) => GIF_URL.test(url) && !DISCORD_ASSET.test(url);

const decode = (value: string) => {
  try {
    return decodeURIComponent(value.replaceAll("+", " "));
  } catch {
    return value;
  }
};

const parameter = (url: string, key: string) => {
  const query = url.indexOf("?");
  if (query === -1) return;
  for (const entry of url.slice(query + 1).split("#", 1)[0].split("&")) {
    const separator = entry.indexOf("=");
    if (separator >= 0 && decode(entry.slice(0, separator)).toLowerCase() === key) {
      return decode(entry.slice(separator + 1));
    }
  }
};

const cleanName = (name?: string) => (name ?? "").replace(/[^\w]/g, "").slice(0, 32);

function stripEmojiEmbeds(message: Message, ids: Set<string>) {
  if (!ids.size || !Array.isArray(message.embeds)) return false;
  const embeds = message.embeds.filter((embed) =>
    ![embed?.url, embed?.image?.url, embed?.thumbnail?.url].some((url) => {
      const asset = url && CDN_ASSET.exec(url);
      return asset && ids.has(asset[1]);
    }),
  );
  if (embeds.length === message.embeds.length) return false;
  message.embeds = embeds;
  return true;
}

export function createRenderer(settings: RenderSettings) {
  const transformed = new Map<string, Set<string>>();
  const own = new Map<string, { shown: string; original: string; links: Map<string, string[]> }>();
  let userId: string | null = null;

  const useAccount = () => {
    if (userId === account.id) return;
    userId = account.id;
    transformed.clear();
    own.clear();
  };

  const remember = <T>(map: Map<string, T>, id: string, value: T, limit: number) => {
    map.delete(id);
    map.set(id, value);
    const oldest = map.keys().next().value;
    if (map.size > limit && oldest !== undefined) map.delete(oldest);
  };

  const rendering = () => settings.renderFakeEmojis || settings.renderFakeGifs;

  const transformSingle = (message: Message) => {
    if (!rendering()) return false;
    const id = message.id;
    const authoredByMe = !!userId && (message.author?.id === userId || (!message.author && !!id && own.has(id)));
    if (!settings.renderOwnMessages && (!userId || authoredByMe)) return false;
    if (typeof message.content !== "string") {
      const ids = id && transformed.get(id);
      return !!ids && settings.renderFakeEmojis && stripEmojiEmbeds(message, ids);
    }

    const original = message.content;
    if (!/https?:\/\//i.test(original)) {
      if (id) {
        if (!authoredByMe || own.get(id)?.shown !== original) own.delete(id);
        const previous = transformed.get(id);
        if (previous && ![...original.matchAll(/<a?:\w+:(\d+)>/g)].some((token) => previous.has(token[1]))) {
          transformed.delete(id);
        }
      }
      return false;
    }
    const parts = original.split(CODE);
    const ids = new Set<string>();
    const links = new Map<string, string[]>();
    const rememberLink = (token: string, url: string) => {
      if (!authoredByMe) return;
      const urls = links.get(token);
      if (urls) urls.push(url);
      else links.set(token, [url]);
    };
    if (settings.renderFakeEmojis) {
      for (let i = 0; i < parts.length; i += 2) {
        parts[i] = parts[i].replace(LINK, (match, label: string | undefined, url: string | undefined) => {
          const target = url ?? match;
          const asset = CDN_ASSET.exec(target);
          if (!asset || match.startsWith("!")) return match;
          if (!settings.transformCompoundSentence && match !== original.trim()) return match;
          const [, emojiId, extension] = asset;
          const emoji = emojis.get(emojiId);
          const flag = parameter(target, "animated")?.toLowerCase();
          const animated = extension.toLowerCase() === "gif" || flag === "true" || flag === "1" ||
            (flag !== "false" && !!emoji?.animated);
          const name = cleanName(parameter(target, "name")) || cleanName(emoji?.name) || cleanName(label) || "emoji";
          const token = `<${animated ? "a" : ""}:${name}:${emojiId}>`;
          ids.add(emojiId);
          rememberLink(token, match);
          return token;
        });
      }
    }
    let content = parts.join("");
    if (settings.renderFakeGifs && content.includes("](")) {
      const alone = /^\[((?:\\.|[^\]\\\n])*)\]\((https?:\/\/[^\s)<>]+)\)$/i.exec(content.trim());
      if (alone && isGifLink(alone[2])) {
        rememberLink(alone[2], alone[0]);
        content = alone[2];
      } else {
        for (let i = 0; i < parts.length; i += 2) {
          parts[i] = parts[i].replace(MARKDOWN_LINK, (match, label: string, url: string) =>
            !match.startsWith("!") && isGifLink(url) && INVISIBLE_LABEL.test(label) ? "" : match,
          );
        }
        if (parts.join("") !== content) content = parts.join("").trim();
      }
    }

    if (id) {
      if (ids.size) remember(transformed, id, ids, 2048);
      else transformed.delete(id);
      if (authoredByMe && content !== original) remember(own, id, { shown: content, original, links }, 256);
      else if (own.get(id)?.shown !== original) own.delete(id);
    }
    if (content !== original) message.content = content;
    const removedEmbeds = stripEmojiEmbeds(message, ids);
    return content !== original || removedEmbeds;
  };

  const visit = (message: Message | null | undefined): boolean => {
    if (!message || typeof message !== "object") return false;
    let changed = transformSingle(message);
    if (visit(message.referenced_message)) changed = true;
    if (Array.isArray(message.message_snapshots)) {
      for (const snapshot of message.message_snapshots) {
        if (visit(snapshot?.message)) changed = true;
      }
    }
    return changed;
  };

  const transformResponse = (res: Phoenix.InterceptedResponse) => {
    if (res.status < 200 || res.status >= 300 || !rendering() ||
        !/\/emojis\/|\]\(/i.test(res.body)) return;
    useAccount();
    const data = res.json<Message | Message[] | { items?: { message?: Message }[]; messages?: Message[][] }>();
    if (!data || typeof data !== "object") return;
    const list = Array.isArray(data) ? data : "items" in data || "messages" in data ? [
      ...(Array.isArray(data.items) ? data.items.map((entry) => entry?.message) : []),
      ...(Array.isArray(data.messages) ? data.messages.flat() : []),
    ] : [data as Message];
    let changed = false;
    for (const message of list) if (visit(message)) changed = true;
    return changed ? { body: data } : undefined;
  };

  return {
    transformMessage(message: Message) {
      useAccount();
      visit(message);
    },
    transformResponse,
    restoreEdit(id: string, content: string) {
      useAccount();
      const previous = own.get(id);
      if (!previous) return content;
      if (content === previous.shown) return previous.original;
      const parts = content.split(CODE);
      const used = new Map<string, number>();
      for (let i = 0; i < parts.length; i += 2) {
        parts[i] = parts[i].replace(/<a?:\w+:\d+>|https?:\/\/[^\s)<>]+/gi, (match) => {
          const index = used.get(match) ?? 0;
          const link = previous.links.get(match)?.[index];
          if (!link) return match;
          used.set(match, index + 1);
          return link;
        });
      }
      return parts.join("");
    },
  };
}
