/** A track's artist text with each credited name as a link; featured artists are muted. */

import React from 'react';
import type { ArtistLink } from '../types';
import { linkSegments } from './creditWording';

const linkStyle: React.CSSProperties = {
  background: 'none',
  border: 'none',
  padding: 0,
  font: 'inherit',
  color: 'inherit',
  cursor: 'pointer',
  textDecoration: 'none',
};

/** For a one-line cell that holds links: wrap instead of cutting the line off, so no name ends up hidden past
 * the ellipsis where it can't be clicked. */
export const WRAP_LINKS: React.CSSProperties = { whiteSpace: 'normal', overflowWrap: 'anywhere', textOverflow: 'clip' };

export function ArtistLinks({
  text,
  artists,
  onOpenArtist,
  style,
}: {
  text: string | null | undefined;
  artists: ArtistLink[] | null | undefined;
  onOpenArtist?: (artist: ArtistLink) => void;
  style?: React.CSSProperties;
}) {
  const segments = linkSegments(text, artists);
  if (!segments.length) return null;
  return (
    <span style={style}>
      {segments.map((segment, i) => {
        if (!segment.link || !onOpenArtist) {
          return <React.Fragment key={i}>{segment.text}</React.Fragment>;
        }
        const link = segment.link;
        const featured = link.role === 'featured';
        return (
          <button
            key={i}
            type="button"
            className="artist-credit-link"
            style={{ ...linkStyle, opacity: featured ? 0.72 : 1 }}
            onClick={(event) => { event.stopPropagation(); onOpenArtist(link); }}
            onMouseEnter={(event) => { event.currentTarget.style.textDecoration = 'underline'; }}
            onMouseLeave={(event) => { event.currentTarget.style.textDecoration = 'none'; }}
            title={`Open ${link.name}`}
            aria-label={`Open artist ${link.name}`}
          >
            {segment.text}
          </button>
        );
      })}
    </span>
  );
}
