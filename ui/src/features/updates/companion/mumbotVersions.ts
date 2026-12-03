import type { User } from "../../../api";

const VERSION = /^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$/;

/** Order of two version numbers for display; a pre-release comes before its release. */
function compare(a: RegExpExecArray, b: RegExpExecArray): number {
  for (const index of [1, 2, 3]) {
    const difference = Number(a[index]) - Number(b[index]);
    if (difference !== 0) return difference;
  }
  const [preA, preB] = [a[4], b[4]];
  if (preA === preB) return 0;
  if (preA === undefined) return 1;
  if (preB === undefined) return -1;
  return preA < preB ? -1 : 1;
}

/**
 * What the "Mumbot version" row shows to everyone (spec 18, FR-18.1, section 5.1): `null` when
 * no Mumbot is connected, else the running version, or the oldest and the newest when several
 * Mumbots run different ones ("0.4.1 – 0.6.1"). `version` is `null` when none announces one.
 * Bots with another product name are not Mumbots.
 */
export function mumbotVersions(
  users: Iterable<Pick<User, "bot" | "product" | "version">>,
): { version: string | null } | null {
  const mumbots = [...users].filter(
    (user) => user.bot !== null && user.product?.toLowerCase() === "mumbot",
  );
  if (mumbots.length === 0) return null;
  const announced = mumbots.flatMap((user) => (user.version === null ? [] : [user.version]));
  const parsed = announced
    .flatMap((text) => {
      const match = VERSION.exec(text);
      return match === null ? [] : [{ text, match }];
    })
    .sort((a, b) => compare(a.match, b.match));
  const oldest = parsed[0];
  const newest = parsed[parsed.length - 1];
  if (oldest === undefined || newest === undefined) return { version: announced[0] ?? null };
  const same = compare(oldest.match, newest.match) === 0;
  return { version: same ? oldest.text : `${oldest.text} – ${newest.text}` };
}
