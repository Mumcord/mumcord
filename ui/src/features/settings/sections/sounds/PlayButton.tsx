/** Round ▶ button of the previews (#1114). */
export function PlayButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button type="button" className="ntf-play" aria-label={label} onClick={onClick}>
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <path d="M8 5v14l11-7z" />
      </svg>
    </button>
  );
}
