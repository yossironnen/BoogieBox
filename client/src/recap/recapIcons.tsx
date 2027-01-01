/** Icons of the Listening recap (the clock and play glyphs come from `components/activityIcons`). */
import React from 'react';

type IconProps = { size?: number };

function icon(children: React.ReactNode) {
  return function RecapGlyph({ size = 16 }: IconProps) {
    return (
      <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"
        strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        {children}
      </svg>
    );
  };
}

/** Calendar with a note: the recap itself. */
export const RecapIcon = icon(<><path d="M8 2v4M16 2v4M3 10h18M21 12V6a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h6" /><circle cx="16" cy="19.5" r="2" /><path d="M18 19.5V14l3 1" /></>);
export const CalendarIcon = icon(<><rect x="3" y="4" width="18" height="17" rx="2" /><path d="M8 2v4M16 2v4M3 10h18" /></>);
export const StreakIcon = icon(<path d="M12 2c1 3-2 4-2 7a3 3 0 0 0 6 0c1 2-1 4-1 4a6 6 0 1 1-9-8c0 2 1 3 2 3-1-3 1-5 4-6z" />);
export const NoteIcon = icon(<><path d="M9 18V5l12-2v13" /><circle cx="6" cy="18" r="3" /><circle cx="18" cy="16" r="3" /></>);
export const PersonIcon = icon(<><circle cx="12" cy="8" r="4" /><path d="M4 21a8 8 0 0 1 16 0" /></>);
export const NewArtistIcon = icon(<><circle cx="10" cy="8" r="4" /><path d="M2 21a8 8 0 0 1 13-6.2M19 15v6M16 18h6" /></>);
export const AlbumIcon = icon(<><circle cx="12" cy="12" r="9" /><circle cx="12" cy="12" r="2.5" /></>);
export const GenreIcon = icon(<><path d="M20.6 12.4 12.6 20.4a2 2 0 0 1-2.8 0l-6.2-6.2a2 2 0 0 1 0-2.8L11.6 3.4a2 2 0 0 1 1.4-.6H19a2 2 0 0 1 2 2v6.2a2 2 0 0 1-.4 1.4z" /><circle cx="16" cy="8" r="1.4" fill="currentColor" stroke="none" /></>);
export const SunIcon = icon(<><circle cx="12" cy="12" r="4" /><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" /></>);
export const PlaylistAddIcon = icon(<path d="M3 6h12M3 12h12M3 18h6M16 14l3 3 3-6" />);
