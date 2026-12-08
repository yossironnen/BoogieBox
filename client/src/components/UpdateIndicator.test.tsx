/** Tests the sidebar update icon and its popup. */

import React from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import UpdateIndicator from './UpdateIndicator';
import type { UpdateNotice } from '../updates/updateNotice';

const url = 'https://github.com/yossironnen/BoogieBox/releases/tag/v0.9.140';
const notice: UpdateNotice = {
  version: '0.9.140',
  url,
  title: 'BoogieBox 0.9.140 is available',
  action: 'Update the server.',
  detail: "Update the server. See what's new.",
};

describe('UpdateIndicator', () => {
  it('opens a popup that links to the release page', () => {
    render(<UpdateIndicator notice={notice} collapsed={false} onSkip={vi.fn()} />);
    expect(screen.queryByTestId('sidebar-update-popup')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'BoogieBox 0.9.140 is available' }));

    const popup = screen.getByTestId('sidebar-update-popup');
    expect(popup.textContent).toContain('Update the server.');
    const link = screen.getByTestId('sidebar-update-link');
    expect(link.getAttribute('href')).toBe(url);
    expect(link.getAttribute('target')).toBe('_blank');
  });

  it('skips this version and closes', () => {
    const onSkip = vi.fn();
    render(<UpdateIndicator notice={notice} collapsed onSkip={onSkip} />);
    fireEvent.click(screen.getByTestId('sidebar-update-button'));

    fireEvent.click(screen.getByRole('button', { name: 'Skip this version' }));

    expect(onSkip).toHaveBeenCalledWith('0.9.140');
    expect(screen.queryByTestId('sidebar-update-popup')).toBeNull();
  });

  it('closes on Escape and on a click outside', () => {
    render(<UpdateIndicator notice={notice} collapsed={false} onSkip={vi.fn()} />);
    const button = screen.getByTestId('sidebar-update-button');
    fireEvent.click(button);
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(screen.queryByTestId('sidebar-update-popup')).toBeNull();

    fireEvent.click(button);
    fireEvent.mouseDown(document.body);
    expect(screen.queryByTestId('sidebar-update-popup')).toBeNull();
  });
});
