import { beforeAll, describe, expect, it } from "vitest";
import type { Language } from "../api";
import {
  english,
  loadBundles,
  SUPPORTED_LANGUAGES,
  type Bundles,
  type TranslationTree,
} from "./resources";

/**
 * Menu items, buttons and links never end with an ellipsis, whatever they open (#1120).
 * Only texts that describe something ongoing and input placeholders keep it; they are listed here.
 * A new key that ends with an ellipsis fails this test until it is either shortened or listed below.
 */
const ONGOING = [
  "admin:channel.saving",
  "admin:channel.rulesLoading",
  "admin:commands.results.alreadyMoving",
  "camera:preview.starting",
  "camera:tile.joining",
  "channelheader:info.descriptionLoading",
  "channels:empty.loading",
  "channels:empty.syncingBig",
  "channels:section.state.reconnecting",
  "channels:moveTo.busy",
  "chat:list.loading",
  "chat:list.syncing",
  "chat:list.syncingFrom",
  "chat:viewer.fullLoading",
  "chat:mumbleCard.querying",
  "chat:pluginCard.loading",
  "chat:audio.loading",
  "chat:historyImage.loading",
  "chat:search.asking",
  "chat:search.askingSlow",
  "chat:search.loading",
  "common:loading",
  "connection:loading",
  "connection:rating.measuring",
  "files:composer.checking",
  "files:card.checking",
  "follow:all.working",
  "mumbleImport:importing",
  "mumbleImport:settings.searching",
  "pluginBrowse:loading",
  "pluginBrowse:prompt.preparing",
  "pluginBrowse:progress.verifying",
  "pluginBrowse:progress.unpacking",
  "pluginBrowse:progress.starting",
  "pluginInstalled:diagnostics.loading",
  "recording:strip.reconnecting",
  "screenshare:choosing",
  "screenshare:settings.checking",
  "screenviewer:starting",
  "serverbrowser:loading",
  "servers:announce.lost",
  "servers:dialog.test.busy",
  "servers:dialog.test.running",
  "servers:status.connecting",
  "servers:password.connecting",
  "servers:channelPassword.joining",
  "settings:loading",
  "settings:identity.phonePreparing",
  "settings:audio.testPlaying",
  "settings:voice.keyWaiting",
  "settings:voice.whisper.keyListening",
  "settings:about.loading",
  "settings:cache.calculating",
  "settings:gamePlugins.loading",
  "settings:mumblePlugins.loading",
  "settings:updates.state.checking",
  "settings:updates.state.downloading",
  "settings:updates.state.verifying",
  "settings:updates.state.installing",
  "settings:hotkeys.recording",
  "settings:screenShare.checking",
  "settings:crashReports.uploadSending",
  "tray:connecting",
  "tray:reconnecting",
  "userpanel:status.connecting",
  "userpanel:status.reconnecting",
  "userpanel:editor.imageBusy",
  "wizard:mic.recording",
  "wizard:mic.playing",
];

/** Input placeholders: the ellipsis invites typing and is not part of an action label. */
const PLACEHOLDERS = [
  "admin:search",
  "admin:channel.parentSearch",
  "admin:perm.rules.whoSearch",
  "admin:perm.groups.addSearch",
  "admin:perm.groups.filter",
  "admin:perm.checkSearch",
];

const ALLOWED = new Set([...ONGOING, ...PLACEHOLDERS]);

/** "…", "...", "⋯" and the ideographic "。。。", optionally followed by space. */
const ELLIPSIS = /(…|\.\.\.|⋯|。。。)\s*$/u;
const PLURAL = /_(zero|one|two|few|many|other)$/;

/** Every text of a bundle as `namespace:key` (plural forms folded onto their base key) with its text. */
function entries(bundles: Bundles): [string, string][] {
  const walk = (tree: TranslationTree, prefix: string): [string, string][] =>
    Object.entries(tree).flatMap(([key, value]) =>
      typeof value === "string"
        ? [[`${prefix}${key}`.replace(PLURAL, ""), value] as [string, string]]
        : walk(value, `${prefix}${key}.`),
    );
  return Object.entries(bundles).flatMap(([namespace, tree]) => walk(tree, `${namespace}:`));
}

const bundles = {} as Record<Language, Bundles>;
beforeAll(async () => {
  for (const language of SUPPORTED_LANGUAGES) bundles[language] = await loadBundles(language);
});

describe("ellipsis on action labels", () => {
  it("lists only English keys that exist and end with an ellipsis", () => {
    const withEllipsis = new Set(
      entries(english)
        .filter(([, text]) => ELLIPSIS.test(text))
        .map(([key]) => key),
    );
    expect([...ALLOWED].filter((key) => !withEllipsis.has(key))).toEqual([]);
  });

  it.each(SUPPORTED_LANGUAGES)("%s: no action label ends with an ellipsis", (language) => {
    const offenders = entries(bundles[language])
      .filter(([key, text]) => !ALLOWED.has(key) && ELLIPSIS.test(text))
      .map(([key, text]) => `${key} = ${text}`);
    expect(offenders).toEqual([]);
  });
});
