export type CompanionIconKind = "info" | "warning" | "ok";

const PATHS: Record<CompanionIconKind, string> = {
  info: "M8 1.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13Zm0 2.75a.9.9 0 1 1 0 1.8.9.9 0 0 1 0-1.8ZM7.25 7.25h1.5v4.5h-1.5v-4.5Z",
  warning:
    "M8 1.6 15 14H1L8 1.6Zm-.75 4.65v3.75h1.5V6.25h-1.5Zm.75 4.6a.9.9 0 1 0 0 1.8.9.9 0 0 0 0-1.8Z",
  ok: "M8 1.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13Zm3.2 4.6L7.1 10.6 4.8 8.3l1-1 1.3 1.3 3.1-3.5 1 1Z",
};

/**
 * The small icon in front of a companion hint. Decorative: the text next to it always says the
 * same, so nothing is carried by the icon or its colour alone (spec 18, section 5.5).
 */
export function CompanionIcon({ kind }: { kind: CompanionIconKind }) {
  return (
    <svg
      className={`cmp-icon cmp-icon--${kind}`}
      viewBox="0 0 16 16"
      width="14"
      height="14"
      aria-hidden="true"
      focusable="false"
      data-icon={kind}
    >
      <path fill="currentColor" fillRule="evenodd" d={PATHS[kind]} />
    </svg>
  );
}
