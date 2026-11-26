export interface Emoji {
  id: string;
  name: string;
  animated: boolean;
  available: boolean;
  managed: boolean;
  guild: string;
  roles: string[];
}

interface Channel {
  guild: string;
  embedLinks: boolean | null;
  externalEmojis: boolean | null;
}

interface GuildRow {
  guild: string;
  emojis: string | null;
  owner: string | null;
  roles: string | null;
}

type ChannelRow = [id: string, embedLinks: 0 | 1 | null, externalEmojis: 0 | 1 | null];

export const emojis = new Map<string, Emoji>();
export const byName = new Map<string, Emoji[]>();
export const channels = new Map<string, Channel>();
const guildEmojis = new Map<string, Set<string>>();
const guildMembership = new Map<string, { owner: string | null; roles: string[] | null }>();
const updatedGuilds = new Set<string>();
const CHANNEL_REFRESH_MS = 30_000;

export const account: { id: string | null; tier: number | null } = { id: null, tier: null };
let refreshedAt = 0;
let pending = false;
let refreshAgain = false;

const replaceEmojis = (guild: string, list: Phoenix.Emoji[]) => {
  for (const id of guildEmojis.get(guild) ?? []) {
    const previous = emojis.get(id);
    if (!previous) continue;
    emojis.delete(id);
    const remaining = (byName.get(previous.name) ?? []).filter((emoji) => emoji.id !== id);
    if (remaining.length) byName.set(previous.name, remaining);
    else byName.delete(previous.name);
  }
  const ids = new Set<string>();
  for (const { id, name, animated, available, managed, roles } of list) {
    if (!id || !name || ids.has(id)) continue;
    const emoji: Emoji = { id, name, animated: !!animated, available: available !== false, managed: !!managed, guild, roles: roles ?? [] };
    emojis.set(id, emoji);
    const existing = byName.get(name);
    if (existing) existing.push(emoji);
    else byName.set(name, [emoji]);
    ids.add(id);
  }
  guildEmojis.set(guild, ids);
};

export const updateEmojis = (guild: string, list: Phoenix.Emoji[]) => {
  if (pending) updatedGuilds.add(guild);
  replaceEmojis(guild, list);
};

export const hasEmojiRole = (emoji: Emoji) =>
  guildMembership.get(emoji.guild)?.roles?.some((role) => emoji.roles.includes(role)) ?? false;

export const ownsGuild = (guild: string) => !!account.id && guildMembership.get(guild)?.owner === account.id;

// Keep the bit operations in SQLite so 64-bit permission masks never round through JS numbers.
const loadChannels = (table: "channel_stubs" | "channels") =>
  phoenix.stores.sql<{ guild: string; entries: string }>(`
    WITH cached AS (
      SELECT ltrim(substr(c.k, 1, 20), '0') AS guild, ltrim(substr(c.k, 22), '0') AS id,
             CAST(COALESCE(a.v, parent.v) AS TEXT) AS access
      FROM ${table} c
      LEFT JOIN channel_access a ON a.k = c.k
      LEFT JOIN channel_access parent ON a.k IS NULL AND parent.k = substr(c.k, 1, 21) ||
        substr('00000000000000000000' || json_extract(CAST(c.v AS TEXT), '$.parent_id'), -20)
    ), permissions AS (
      SELECT guild, id, json_extract(access, '$[0]') AS original, json_extract(access, '$[1]') AS effective
      FROM cached
    )
    SELECT guild, json_group_array(json_array(id,
      CASE WHEN guild = '' OR (original & 8) != 0 THEN 1 ELSE (effective & 16384) != 0 END,
      CASE WHEN guild = '' OR (original & 8) != 0 THEN 1 ELSE (effective & 262144) != 0 END
    )) AS entries FROM permissions GROUP BY guild
  `).catch(() => phoenix.stores.sql<{ guild: string; entries: string }>(`
    SELECT ltrim(substr(k, 1, 20), '0') AS guild,
           json_group_array(json_array(ltrim(substr(k, 22), '0'), NULL, NULL)) AS entries
    FROM ${table} GROUP BY guild
  `).catch(() => []));

const load = async (id: string) => {
  const [guilds, stubs, full] = await Promise.all([
    phoenix.stores.sql<GuildRow>(`
      SELECT ltrim(g.k, '0') AS guild, json_extract(CAST(g.v AS TEXT), '$.emojis') AS emojis,
             json_extract(CAST(g.v AS TEXT), '$.properties.owner_id') AS owner,
             json_extract(CAST(m.v AS TEXT), '$.roles') AS roles
      FROM guilds g LEFT JOIN members m ON m.k = g.k || ':' || ?
    `, id.padStart(20, "0")),
    loadChannels("channel_stubs"),
    loadChannels("channels"),
  ]);
  if ((await phoenix.discord.me())?.id !== id) {
    refreshAgain = true;
    return;
  }
  for (const { guild, emojis, owner, roles } of guilds) {
    if (!updatedGuilds.has(guild)) replaceEmojis(guild, emojis ? JSON.parse(emojis) as Phoenix.Emoji[] : []);
    guildMembership.set(guild, { owner, roles: roles ? JSON.parse(roles) as string[] : null });
  }
  channels.clear();
  for (const { guild, entries } of [...stubs, ...full]) {
    for (const [id, embedLinks, externalEmojis] of JSON.parse(entries) as ChannelRow[]) {
      const previous = channels.get(id);
      channels.set(id, {
        guild,
        embedLinks: embedLinks === null ? previous?.embedLinks ?? null : !!embedLinks,
        externalEmojis: externalEmojis === null ? previous?.externalEmojis ?? null : !!externalEmojis,
      });
    }
  }
  refreshedAt = Date.now();
};

export const refresh = async (force = false) => {
  if (pending) {
    refreshAgain ||= force;
    return;
  }
  pending = true;
  try {
    const user = await phoenix.discord.me();
    const id = user?.id ?? null;
    const switched = id !== account.id;
    if (switched) {
      emojis.clear();
      byName.clear();
      channels.clear();
      guildEmojis.clear();
      guildMembership.clear();
      refreshedAt = 0;
    }
    account.id = id;
    account.tier = user ? user.premium_type ?? 0 : null;
    if (id && (switched || force || Date.now() - refreshedAt >= CHANNEL_REFRESH_MS)) await load(id);
  } catch (error) {
    phoenix.log.warn(`reading the emoji cache: ${error}`);
  } finally {
    updatedGuilds.clear();
    pending = false;
    if (refreshAgain) {
      refreshAgain = false;
      void refresh(true);
    }
  }
};
