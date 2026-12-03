/**
 * Ear glyph of Listen, the same shape as the "Listening only" marker in the member list.
 * `muted` strikes it through: listened at 0 % (FR-17.20).
 */
export function EarIcon({ muted = false }: { muted?: boolean }) {
  return (
    <svg
      className="listen-ear"
      viewBox="0 0 24 24"
      width="16"
      height="16"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      <path d="M6 8.5a6 6 0 1 1 12 0c0 3-2 4.5-3 5.5s-1.5 2-1.5 3.5a3 3 0 0 1-6 0M9 8.5a3 3 0 0 1 6 0" />
      {muted && <path d="M4 3l16 18" />}
    </svg>
  );
}
