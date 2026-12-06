import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import type { BoogieMixDeepAnalysisStatus, BoogieMixSetupSnapshot } from '../types';
import BoogieMixSetupCard, {
  beatGridWarningText, setupReason, setupStatusText, setupStepLabel, setupView, soundModelStatusText, soundModelView,
  soundProfilesText,
} from './BoogieMixSetupCard';

const GB = 1024 * 1024 * 1024;

function snap(over: Partial<BoogieMixSetupSnapshot> = {}): BoogieMixSetupSnapshot {
  return {
    supported: true,
    state: 'idle',
    kind: null,
    step: null,
    stepPercent: null,
    startedAtMs: null,
    finishedAtMs: null,
    error: null,
    exitCode: null,
    lines: [],
    installed: false,
    freeBytes: 40 * GB,
    requiredBytes: 6 * GB,
    soundModel: 'missing',
    soundModelRequiredBytes: 400_000_000,
    ...over,
  };
}

function runtime(enabled: boolean, gpu = false): BoogieMixDeepAnalysisStatus['runtime'] {
  const c = { available: enabled, version: null, detail: null };
  return {
    pythonAvailable: enabled, ffmpegAvailable: true, demucsCallable: enabled, torchAvailable: enabled,
    gpuAvailable: gpu, enabled, details: [], missingCapabilities: [], summary: '',
    python: c, ffmpeg: c, demucs: c, torch: c, gpu: c,
  };
}

describe('setup helpers', () => {
  it('labels steps and falls back to the key', () => {
    expect(setupStepLabel('torch')).toBe('Installing PyTorch (the largest download)');
    expect(setupStepLabel('sound_model')).toBe('Download the sound model (327 MB)');
    expect(setupStepLabel('mystery')).toBe('mystery');
  });

  it('words every reason key', () => {
    const s = { freeBytes: 2 * GB, exitCode: 3 };
    expect(setupReason('low_disk', s)).toBe('Not enough free space: setup needs 6 GB and 2.0 GB is free.');
    expect(setupReason('low_disk', s, '400 MB')).toBe('Not enough free space: setup needs 400 MB and 2.0 GB is free.');
    expect(setupReason('exit_code', s)).toContain('(code 3)');
    expect(setupReason('exit_code', null)).toContain('(code ?)');
    for (const key of ['jobs_running', 'script_missing', 'spawn_failed', 'wait_failed', 'verify_failed', 'remove_failed', 'already_running', 'not_installed']) {
      expect(setupReason(key, s)).not.toBe(key);
    }
    expect(setupReason('Server error 500', s)).toBe('Server error 500');
  });

  it('picks the view from the run state and the runtime', () => {
    expect(setupView(snap({ state: 'running' }), runtime(true))).toBe('running');
    expect(setupView(snap({ state: 'failed' }), runtime(true))).toBe('failed');
    expect(setupView(snap({ installed: true }), runtime(true))).toBe('ready');
    expect(setupView(snap({ installed: false }), runtime(true))).toBe('ready_legacy');
    expect(setupView(snap({ supported: false }), runtime(true))).toBe('ready');
    expect(setupView(snap({ state: 'cancelled' }), runtime(false))).toBe('cancelled');
    expect(setupView(snap(), null)).toBe('not_installed');
    // A sound model download doesn't change the environment's status.
    expect(setupView(snap({ kind: 'sound_model', state: 'running', installed: true }), runtime(true))).toBe('ready');
    expect(setupView(snap({ kind: 'sound_model', state: 'failed', installed: true }), runtime(true))).toBe('ready');
  });

  it('picks the sound model row', () => {
    expect(soundModelView(snap(), runtime(true))).toBe('missing');
    expect(soundModelView(snap(), runtime(false))).toBe('hidden');
    expect(soundModelView(snap({ soundModel: 'ready' }), null)).toBe('ready');
    expect(soundModelView(snap({ kind: 'full', state: 'running' }), runtime(true))).toBe('hidden');
    expect(soundModelView(snap({ kind: 'sound_model', state: 'running' }), runtime(true))).toBe('running');
    expect(soundModelView(snap({ kind: 'sound_model', state: 'failed' }), runtime(true))).toBe('failed');
    expect(soundModelView(snap({ kind: 'full', state: 'failed' }), runtime(true))).toBe('missing');
    expect(soundModelStatusText('running')).toBe('Download the sound model (327 MB)');
    expect(soundModelStatusText('ready')).toBe('Sound model ready');
    expect(soundModelStatusText('missing')).toBe('Sound model not downloaded');
    expect(soundModelStatusText('failed')).toBe('Sound model not downloaded');
    expect(soundProfilesText({ profiled: 18_250, total: 59_731 })).toBe('18,250 of 59,731 tracks have a sound profile');
  });

  it('writes the status row', () => {
    const s = snap({ state: 'running', step: { index: 4, total: 9, key: 'torch' } });
    expect(setupStatusText('running', s, null)).toBe('Installing · step 4 of 9: Installing PyTorch (the largest download)');
    expect(setupStatusText('running', snap({ state: 'running' }), null)).toBe('Installing · step 1 of 8: Finding or installing Python 3.12');
    expect(setupStatusText('ready', s, runtime(true, true))).toBe('Ready · GPU (CUDA)');
    expect(setupStatusText('ready', s, runtime(true))).toBe('Ready · CPU only');
    expect(setupStatusText('ready_legacy', s, null)).toBe('Ready · set up by an earlier installer');
    expect(setupStatusText('failed', s, null)).toBe('Setup failed');
    expect(setupStatusText('cancelled', s, null)).toBe('Setup cancelled');
    expect(setupStatusText('not_installed', s, null)).toBe('Not installed');
  });

  it('says why beat tracking isn\'t working', () => {
    expect(beatGridWarningText({ problem: 'ffmpeg_missing', tracks: 1_212 })).toBe(
      "The analysis worker can't find FFmpeg. 1,212 tracks analysed without beat grids. Mixes use track BPM instead. Details are in Logs.",
    );
    expect(beatGridWarningText({ problem: 'madmom_missing', tracks: 1 })).toBe(
      "madmom isn't installed. 1 track analysed without a beat grid. Mixes use track BPM instead. Details are in Logs.",
    );
    expect(beatGridWarningText({ problem: 'failed', tracks: 5 })).toBe(
      'It failed on the last 5 tracks. Mixes use track BPM instead. Details are in Logs.',
    );
    expect(beatGridWarningText({ problem: 'timeout', tracks: 5 })).toBe(
      'It timed out on the last 5 tracks. Mixes use track BPM instead. Details are in Logs.',
    );
    expect(beatGridWarningText({ problem: 'mystery', tracks: 5 })).toBe('Mixes use track BPM instead. Details are in Logs.');
  });
});

describe('BoogieMixSetupCard', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('shows Install with the free space when not installed, and starts setup', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockResolvedValue(snap());
    const install = vi.spyOn(api.boogiemix, 'installDeepAnalysis').mockResolvedValue(snap({ state: 'running' }));
    render(<BoogieMixSetupCard runtime={runtime(false)} onChanged={vi.fn()} />);

    expect(await screen.findByText('Not installed')).toBeInTheDocument();
    expect(screen.getByText('Needs 6 GB free · 40 GB free now')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Install' }));
    await waitFor(() => expect(install).toHaveBeenCalled());
    expect(await screen.findByText('Installing · step 1 of 8: Finding or installing Python 3.12')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Cancel' })).toBeInTheDocument();
  });

  it('warns under the status row while beat tracking isn\'t working, only once deep analysis is ready', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockResolvedValue(snap({ installed: true, soundModel: 'ready' }));
    vi.spyOn(api.boogiemix, 'soundProfilesStatus').mockResolvedValue({ profiled: 0, total: 0 } as never);
    const beatGrid = { problem: 'ffmpeg_missing', tracks: 212 };
    const { rerender } = render(<BoogieMixSetupCard runtime={runtime(true)} beatGrid={beatGrid} onChanged={vi.fn()} />);

    const warning = await screen.findByTestId('beat-grid-warning');
    expect(warning).toHaveTextContent("Beat tracking isn't working");
    expect(warning).toHaveTextContent("The analysis worker can't find FFmpeg. 212 tracks analysed without beat grids.");

    rerender(<BoogieMixSetupCard runtime={runtime(true)} beatGrid={null} onChanged={vi.fn()} />);
    expect(screen.queryByTestId('beat-grid-warning')).not.toBeInTheDocument();
    rerender(<BoogieMixSetupCard runtime={runtime(false)} beatGrid={beatGrid} onChanged={vi.fn()} />);
    expect(screen.queryByTestId('beat-grid-warning')).not.toBeInTheDocument();
  });

  it('shows the reason when the server refuses to start', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockResolvedValue(snap());
    vi.spyOn(api.boogiemix, 'installDeepAnalysis').mockRejectedValue(new Error('jobs_running'));
    render(<BoogieMixSetupCard runtime={runtime(false)} onChanged={vi.fn()} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Install' }));
    expect(await screen.findByText(/Pause it and wait for the current track/)).toBeInTheDocument();
  });

  it('polls while running, then calls onChanged when setup ends', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const status = vi.spyOn(api.boogiemix, 'deepAnalysisSetup')
      .mockResolvedValueOnce(snap({ state: 'running', step: { index: 2, total: 8, key: 'venv' } }))
      .mockResolvedValue(snap({ state: 'succeeded', installed: true }));
    const onChanged = vi.fn();
    render(<BoogieMixSetupCard runtime={runtime(true)} onChanged={onChanged} />);
    expect(await screen.findByText('Installing · step 2 of 8: Creating the Python environment')).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: 'Setup progress' })).toBeInTheDocument();

    await act(async () => { await vi.advanceTimersByTimeAsync(2100); });
    expect(status).toHaveBeenCalledTimes(2);
    expect(await screen.findByText('Ready · CPU only')).toBeInTheDocument();
    expect(onChanged).toHaveBeenCalledTimes(1);
  });

  it('asks before cancelling and sends the cancel', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockResolvedValue(snap({ state: 'running' }));
    const cancel = vi.spyOn(api.boogiemix, 'cancelDeepAnalysisSetup').mockResolvedValue(snap({ state: 'running' }));
    render(<BoogieMixSetupCard runtime={null} onChanged={vi.fn()} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(screen.getByText('What was installed so far is deleted.')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Keep installing' }));
    expect(cancel).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    fireEvent.click(screen.getByRole('button', { name: 'Cancel setup' }));
    await waitFor(() => expect(cancel).toHaveBeenCalled());
  });

  it('removes a ready environment after confirming and reloads the runtime', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockResolvedValue(snap({ installed: true, state: 'succeeded' }));
    const remove = vi.spyOn(api.boogiemix, 'removeDeepAnalysis').mockResolvedValue(snap());
    const onChanged = vi.fn();
    render(<BoogieMixSetupCard runtime={runtime(true, true)} onChanged={onChanged} />);
    expect(await screen.findByText('Ready · GPU (CUDA)')).toBeInTheDocument();
    expect(screen.queryByText(/free now/)).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Remove' }));
    expect(screen.getByText(/Analysis already stored for your tracks is kept/)).toBeInTheDocument();
    const removeButtons = screen.getAllByRole('button', { name: 'Remove' });
    fireEvent.click(removeButtons[removeButtons.length - 1]);
    await waitFor(() => expect(remove).toHaveBeenCalled());
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
  });

  it('shows the failure reason, Try again, and the output toggle', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockResolvedValue(
      snap({ state: 'failed', error: 'exit_code', exitCode: 1, lines: ['Collecting torch', 'ERROR: no space'] }),
    );
    render(<BoogieMixSetupCard runtime={runtime(false)} onChanged={vi.fn()} />);
    expect(await screen.findByText('Setup failed')).toBeInTheDocument();
    expect(screen.getByText(/Setup stopped with an error \(code 1\)/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Show setup output' }));
    expect(screen.getByTestId('boogiemix-setup-output')).toHaveTextContent('ERROR: no space');
    fireEvent.click(screen.getByRole('button', { name: 'Hide setup output' }));
    expect(screen.queryByTestId('boogiemix-setup-output')).not.toBeInTheDocument();
  });

  it('says there is no output yet for a run without lines', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockResolvedValue(snap({ state: 'cancelled' }));
    render(<BoogieMixSetupCard runtime={runtime(false)} onChanged={vi.fn()} />);
    expect(await screen.findByText('Setup cancelled')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Install' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Show setup output' }));
    expect(screen.getByTestId('boogiemix-setup-output')).toHaveTextContent('No output yet.');
  });

  it('marks an older installer environment as ready without Remove', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockResolvedValue(snap({ installed: false }));
    render(<BoogieMixSetupCard runtime={runtime(true)} onChanged={vi.fn()} />);
    expect(await screen.findByText('Ready · set up by an earlier installer')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Remove' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Install' })).not.toBeInTheDocument();
  });

  it('shows the install.sh hint and no buttons on Linux', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockResolvedValue(snap({ supported: false, freeBytes: null }));
    render(<BoogieMixSetupCard runtime={runtime(false)} onChanged={vi.fn()} />);
    expect(await screen.findByText(/On Linux, deep analysis is set up by the installer/)).toBeInTheDocument();
    expect(screen.getByText('sudo ./install.sh --with-boogiemix')).toBeInTheDocument();
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
  });

  it('keeps showing the intro when the status call fails', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockRejectedValue(new Error('Server error 500'));
    render(<BoogieMixSetupCard runtime={null} onChanged={vi.fn()} />);
    expect(screen.getByText('Deep Analysis 2.0')).toBeInTheDocument();
    await waitFor(() => expect(api.boogiemix.deepAnalysisSetup).toHaveBeenCalled());
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
  });

  it('counts the step percent into the setup progress bar', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockResolvedValue(
      snap({ state: 'running', kind: 'full', step: { index: 8, total: 9, key: 'sound_model' }, stepPercent: 50 }),
    );
    render(<BoogieMixSetupCard runtime={null} onChanged={vi.fn()} />);
    expect(await screen.findByText('Installing · step 8 of 9: Download the sound model (327 MB)')).toBeInTheDocument();
    const bar = screen.getByRole('progressbar', { name: 'Setup progress' }) as HTMLProgressElement;
    expect(bar.max).toBe(9);
    expect(bar.value).toBeCloseTo(7.5);
    expect(screen.queryByTestId('boogiemix-sound-model')).not.toBeInTheDocument();
  });

  it('downloads the sound model into a ready environment and cancels without asking', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockResolvedValue(snap({ installed: true, state: 'succeeded', kind: 'full' }));
    const running = snap({
      installed: true, state: 'running', kind: 'sound_model', step: { index: 1, total: 1, key: 'sound_model' }, stepPercent: 30,
    });
    const download = vi.spyOn(api.boogiemix, 'downloadSoundModel').mockResolvedValue(running);
    const cancel = vi.spyOn(api.boogiemix, 'cancelDeepAnalysisSetup').mockResolvedValue(snap({
      installed: true, state: 'cancelled', kind: 'sound_model',
    }));
    render(<BoogieMixSetupCard runtime={runtime(true)} onChanged={vi.fn()} />);
    expect(await screen.findByText('Sound model not downloaded')).toBeInTheDocument();
    expect(screen.getByText('Ready · CPU only')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Download' }));
    await waitFor(() => expect(download).toHaveBeenCalled());
    expect(await screen.findByText('Download the sound model (327 MB)')).toBeInTheDocument();
    // The environment stays ready, with no Remove while the download runs.
    expect(screen.getByText('Ready · CPU only')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Remove' })).not.toBeInTheDocument();
    const bar = screen.getByRole('progressbar', { name: 'Sound model progress' }) as HTMLProgressElement;
    expect(bar.value).toBe(30);
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(cancel).toHaveBeenCalled());
    expect(screen.queryByText('What was installed so far is deleted.')).not.toBeInTheDocument();
    expect(await screen.findByRole('button', { name: 'Download' })).toBeInTheDocument();
  });

  it('shows a ready sound model with the profile count and no Download button', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockResolvedValue(snap({ installed: true, soundModel: 'ready' }));
    const counts = vi.spyOn(api.boogiemix, 'soundProfilesStatus').mockResolvedValue({
      modelReady: true, profiled: 1200, total: 4000, running: true, failed: 0, paused: false, hold: null,
    });
    render(<BoogieMixSetupCard runtime={runtime(true)} onChanged={vi.fn()} />);
    expect(await screen.findByText('Sound model ready')).toBeInTheDocument();
    expect(await screen.findByText('1,200 of 4,000 tracks have a sound profile')).toBeInTheDocument();
    expect(counts).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('button', { name: 'Download' })).not.toBeInTheDocument();
  });

  it('asks for the profile count only once the model is there', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockResolvedValue(snap({ installed: true }));
    const counts = vi.spyOn(api.boogiemix, 'soundProfilesStatus');
    render(<BoogieMixSetupCard runtime={runtime(true)} onChanged={vi.fn()} />);
    expect(await screen.findByText('Sound model not downloaded')).toBeInTheDocument();
    expect(counts).not.toHaveBeenCalled();
    expect(screen.queryByTestId('sound-profiles-progress')).not.toBeInTheDocument();
  });

  it('shows why a sound model download failed, without offering a reinstall', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockResolvedValue(snap({
      installed: true, state: 'failed', kind: 'sound_model', error: 'exit_code', exitCode: 1, lines: ['Could not download the sound model.'],
    }));
    render(<BoogieMixSetupCard runtime={runtime(true)} onChanged={vi.fn()} />);
    expect(await screen.findByText('Sound model not downloaded')).toBeInTheDocument();
    expect(screen.getByText(/Setup stopped with an error \(code 1\)/)).toBeInTheDocument();
    expect(screen.getByText('Ready · CPU only')).toBeInTheDocument();
    expect(screen.queryByText('Setup failed')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Try again' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Download' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Show setup output' }));
    expect(screen.getByTestId('boogiemix-setup-output')).toHaveTextContent('Could not download the sound model.');
  });

  it('offers the sound model download on Linux and words a refusal with its own size', async () => {
    vi.spyOn(api.boogiemix, 'deepAnalysisSetup').mockResolvedValue(snap({ supported: false, freeBytes: GB / 8 }));
    vi.spyOn(api.boogiemix, 'downloadSoundModel').mockRejectedValue(new Error('low_disk'));
    render(<BoogieMixSetupCard runtime={runtime(true)} onChanged={vi.fn()} />);
    expect(await screen.findByText(/On Linux, deep analysis is set up by the installer/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Download' }));
    expect(await screen.findByText('Not enough free space: setup needs 400 MB and 128 MB is free.')).toBeInTheDocument();
  });
});
