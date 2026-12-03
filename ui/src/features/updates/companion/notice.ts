import type { CompanionUpdate } from "../../../api";
import { COMPANION_PRODUCT } from "./products";

/** An outdated companion with everything the notice shows about it. */
export interface NoticeCompanion {
  update: CompanionUpdate;
  running: string;
  latest: string;
  url: string;
}

/** The companions of a server the notice lists: outdated and not dismissed (FR-18.13). */
export function noticeCompanions(companions: readonly CompanionUpdate[]): NoticeCompanion[] {
  return companions.flatMap((update) =>
    update.notice &&
    update.state === "outdated" &&
    update.running !== null &&
    update.latest !== null &&
    update.releaseUrl !== null
      ? [{ update, running: update.running, latest: update.latest, url: update.releaseUrl }]
      : [],
  );
}

/** The notice title, with `server` as it should appear in it. */
export function noticeTitle(
  t: (key: string, values: Record<string, string>) => string,
  companions: readonly NoticeCompanion[],
  server: string,
): string {
  const security = companions.some(({ update }) => update.security);
  const only = companions.length === 1 ? companions[0] : undefined;
  if (only !== undefined) {
    return t(security ? "companionNotice.titleSecurityOne" : "companionNotice.titleOne", {
      product: COMPANION_PRODUCT[only.update.companion],
      server,
    });
  }
  return t(security ? "companionNotice.titleSecurityMany" : "companionNotice.titleMany", {
    server,
  });
}
