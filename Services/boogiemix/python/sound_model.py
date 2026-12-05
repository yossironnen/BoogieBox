"""Deep Analysis 2.0 sound model: where the PANNs CNN14 checkpoint lives and how setup downloads it.

    python sound_model.py --dest <dir>            download into <dir> (resumes a partial file)
    python sound_model.py --dest <dir> --check    exit 0 when the model is there

Standard library only, so it runs before (or without) PyTorch. Prints `##BB-PROGRESS n` lines (0-100) that the
server's in-app setup turns into a progress bar, and plain lines for the setup output.
"""
import argparse
import hashlib
import http.client
import os
import sys
import time
import urllib.error
import urllib.request

MODEL_FILE = 'Cnn14_mAP=0.431.pth'
MODEL_BYTES = 327428481
MODEL_SHA256 = '0dc499e40e9761ef5ea061ffc77697697f277f6a960894903df3ada000e34b31'
# Zenodo record 3987831 (CC BY 4.0). BOOGIEBOX_SOUND_MODEL_URL adds a mirror, tried first.
MODEL_URLS = ['https://zenodo.org/records/3987831/files/Cnn14_mAP%3D0.431.pth?download=1']
USER_AGENT = 'BoogieBox-setup'
ATTEMPTS_PER_URL = 4
RETRY_DELAYS_S = (3, 10, 30)
CHUNK = 1 << 20

EXIT_OK = 0
EXIT_FAILED = 1
EXIT_MISSING = 3


def model_path(model_dir):
    return os.path.join(model_dir, MODEL_FILE)


def is_ready(model_dir):
    """The model is there when the final file has the expected size (the download checks the SHA-256 before it
    gives the file its final name)."""
    try:
        return os.path.getsize(model_path(model_dir)) == MODEL_BYTES
    except OSError:
        return False


def sha256_of(path):
    digest = hashlib.sha256()
    with open(path, 'rb') as f:
        for block in iter(lambda: f.read(CHUNK), b''):
            digest.update(block)
    return digest.hexdigest()


def say(message):
    print(message, flush=True)


def _progress(done, total):
    print(f'##BB-PROGRESS {min(100, int(done * 100 / total)) if total else 0}', flush=True)


def _fetch(url, part, expected_bytes, timeout):
    """Downloads `url` into `part`, resuming from its current size. Returns the final size."""
    have = os.path.getsize(part) if os.path.exists(part) else 0
    if have > expected_bytes:
        os.remove(part)
        have = 0
    if have == expected_bytes:
        return have
    request = urllib.request.Request(url, headers={'User-Agent': USER_AGENT})
    if have:
        request.add_header('Range', f'bytes={have}-')
    with urllib.request.urlopen(request, timeout=timeout) as response:
        if have and response.status != 206:
            have = 0  # The server ignored the range: start over.
        mode = 'ab' if have else 'wb'
        next_report = (have * 10 // expected_bytes + 1) * expected_bytes // 10
        with open(part, mode) as out:
            while True:
                block = response.read(CHUNK)
                if not block:
                    break
                out.write(block)
                have += len(block)
                if have > expected_bytes:
                    raise ValueError('the server sent more than the model size')
                if have >= next_report:
                    say(f'Downloaded {have // 1_000_000} of {expected_bytes // 1_000_000} MB')
                    _progress(have, expected_bytes)
                    next_report += expected_bytes // 10
    return have


def download(model_dir, urls=None, expected_bytes=MODEL_BYTES, expected_sha256=MODEL_SHA256, timeout=60,
             delays=RETRY_DELAYS_S, attempts=ATTEMPTS_PER_URL):
    """Downloads the model into `model_dir` unless it is there. Resumes `<file>.part`, retries each URL, checks
    the SHA-256, then renames. Returns True when the model is ready."""
    final = model_path(model_dir)
    if os.path.exists(final) and os.path.getsize(final) == expected_bytes:
        say('The sound model is already downloaded.')
        _progress(1, 1)
        return True
    os.makedirs(model_dir, exist_ok=True)
    part = final + '.part'
    urls = list(urls or [])
    mirror = os.environ.get('BOOGIEBOX_SOUND_MODEL_URL', '').strip()
    if mirror:
        urls.insert(0, mirror)
    urls = urls or list(MODEL_URLS)
    for url in urls:
        for attempt in range(attempts):
            try:
                say(f'Downloading the sound model from {url.split("?")[0]}'
                    + (f' (attempt {attempt + 1})' if attempt else ''))
                size = _fetch(url, part, expected_bytes, timeout)
            except (OSError, ValueError, urllib.error.URLError, http.client.HTTPException) as e:
                say(f'Download interrupted: {e}')
                if attempt + 1 < attempts:
                    time.sleep(delays[min(attempt, len(delays) - 1)] if delays else 0)
                continue
            if size != expected_bytes:
                say(f'Download ended early ({size} of {expected_bytes} bytes); resuming.')
                continue
            say('Checking the download...')
            if sha256_of(part) != expected_sha256:
                say('The download failed its checksum; starting over.')
                os.remove(part)
                continue
            os.replace(part, final)
            _progress(1, 1)
            say(f'Sound model ready: {final}')
            return True
    say('Could not download the sound model.')
    return False


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('--dest', required=True, help='folder that holds the model file')
    parser.add_argument('--check', action='store_true', help='only report whether the model is there')
    parser.add_argument('--url', action='append', default=[], help='download from this URL instead')
    args = parser.parse_args(argv)
    if args.check:
        return EXIT_OK if is_ready(args.dest) else EXIT_MISSING
    return EXIT_OK if download(args.dest, args.url) else EXIT_FAILED


if __name__ == '__main__':
    sys.exit(main())
