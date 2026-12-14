"""
Thin wrapper around 'python -m demucs' that monkey-patches torchaudio.save
to use soundfile instead of TorchCodec (which requires FFmpeg shared DLLs).
Accepts the same CLI arguments as 'python -m demucs'.

demucs_host.py applies the same patch and runs the same command line, with
the model kept loaded between tracks.
"""
import sys


def patch_torchaudio_save():
    """Patch torchaudio.save before Demucs imports it (stems as 16-bit WAV via soundfile)."""
    try:
        import torchaudio as _ta
        import soundfile as _sf
        import torch as _torch

        def _save_via_soundfile(uri, src, sample_rate, channels_first=True, **kwargs):
            data = src.numpy() if isinstance(src, _torch.Tensor) else src
            if data.ndim == 2:
                data = data.T if channels_first else data
            _sf.write(str(uri), data, sample_rate, format="WAV", subtype="PCM_16")

        _ta.save = _save_via_soundfile
    except Exception:
        pass  # If patching fails, let Demucs fail naturally


if __name__ == "__main__":
    patch_torchaudio_save()
    from demucs.__main__ import main  # noqa: E402
    main()
    sys.exit(0)
