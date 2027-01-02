/**
 * Glyphs of the guest jukebox, shared by the host's panel and the guest page.
 */

type IconProps = { size?: number; style?: React.CSSProperties };

function Icon({ size = 16, style, children }: IconProps & { children: React.ReactNode }) {
  return (
    <svg
      width={size}
      height={size}
      style={{ flexShrink: 0, ...style }}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {children}
    </svg>
  );
}

export function JukeboxIcon(props: IconProps) {
  return (
    <Icon {...props}>
      <path d="M5 21V10a7 7 0 0 1 14 0v11z" />
      <path d="M9 11v-1a3 3 0 0 1 6 0v1z" />
      <path d="M9 15h6M9 18h6" />
    </Icon>
  );
}

export function QrIcon(props: IconProps) {
  return (
    <Icon {...props}>
      <rect x="3" y="3" width="7" height="7" rx="1" />
      <rect x="14" y="3" width="7" height="7" rx="1" />
      <rect x="3" y="14" width="7" height="7" rx="1" />
      <path d="M14 14h3v3M21 14v.01M14 21h.01M18 21h3v-3" />
    </Icon>
  );
}

export function GuestIcon(props: IconProps) {
  return <Icon {...props}><circle cx="12" cy="8" r="4" /><path d="M4 21a8 8 0 0 1 16 0" /></Icon>;
}

export function NoteIcon(props: IconProps) {
  return <Icon {...props}><path d="M9 18V5l12-2v13" /><circle cx="6" cy="18" r="3" /><circle cx="18" cy="16" r="3" /></Icon>;
}

export function TickIcon(props: IconProps) {
  return <Icon {...props}><path d="M20 6 9 17l-5-5" /></Icon>;
}

export function CrossIcon(props: IconProps) {
  return <Icon {...props}><path d="M18 6 6 18M6 6l12 12" /></Icon>;
}

export function PlusIcon(props: IconProps) {
  return <Icon {...props}><path d="M12 5v14M5 12h14" /></Icon>;
}

export function BlockIcon(props: IconProps) {
  return <Icon {...props}><circle cx="12" cy="12" r="9" /><path d="m5.6 5.6 12.8 12.8" /></Icon>;
}

export function SearchIcon(props: IconProps) {
  return <Icon {...props}><circle cx="11" cy="11" r="7" /><path d="m21 21-4.3-4.3" /></Icon>;
}

export function ClockIcon(props: IconProps) {
  return <Icon {...props}><circle cx="12" cy="12" r="9" /><path d="M12 7v5l3 2" /></Icon>;
}

export function NextIcon(props: IconProps) {
  return <Icon {...props}><path d="M4 6h12M4 12h12M4 18h7" /><path d="m16 15 5 3-5 3z" /></Icon>;
}

export function PauseIcon(props: IconProps) {
  return <Icon {...props}><path d="M9 5v14M15 5v14" /></Icon>;
}

export function PlayIcon(props: IconProps) {
  return <Icon {...props}><path d="M7 4v16l13-8z" /></Icon>;
}

export function StopIcon(props: IconProps) {
  return <Icon {...props}><rect x="6" y="6" width="12" height="12" rx="1" /></Icon>;
}
