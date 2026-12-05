import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import CopiesChip from './CopiesChip';

describe('CopiesChip', () => {
  it('counts the row itself and its other copies, and lists them in the tooltip', () => {
    render(
      <CopiesChip
        track={{
          copies: [
            { id: 't2', format: 'MP3', folder: '/music/mp3/Fantasy' },
            { id: 't3', format: 'FLAC', folder: '/downloads/Fantasy' },
          ],
        }}
      />,
    );
    const chip = screen.getByTestId('copies-chip');
    expect(chip).toHaveTextContent('3 copies');
    expect(chip).toHaveAttribute('title', 'MP3 · /music/mp3/Fantasy\nFLAC · /downloads/Fantasy');
  });

  it('renders nothing for a track held in one file', () => {
    const { container } = render(<CopiesChip track={{}} />);
    expect(container).toBeEmptyDOMElement();
  });
});
