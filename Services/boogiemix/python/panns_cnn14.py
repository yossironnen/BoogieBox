# The CNN14 network below is adapted from PANNs (https://github.com/qiuqiangkong/audioset_tagging_cnn,
# pytorch/models.py). Changes: the spectrogram and log-mel layers are rebuilt in plain PyTorch from the
# kernels stored in the checkpoint (no torchlibrosa), and the SpecAugment layer is left out (training only).
#
# The MIT License
#
# Copyright (c) 2018-2020 Qiuqiang Kong
#
# Permission is hereby granted, free of charge, to any person obtaining a copy
# of this software and associated documentation files (the "Software"), to deal
# in the Software without restriction, including without limitation the rights
# to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
# copies of the Software, and to permit persons to whom the Software is
# furnished to do so, subject to the following conditions:
#
# The above copyright notice and this permission notice shall be included in
# all copies or substantial portions of the Software.
#
# THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
# IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
# FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
# AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
# LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
# OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
# THE SOFTWARE.
#
# The pretrained weights (Cnn14_mAP=0.431.pth, Zenodo record 3987831) are by Kong, Cao, Iqbal, Wang, Wang and
# Plumbley, "PANNs: Large-Scale Pretrained Audio Neural Networks for Audio Pattern Recognition", licensed
# CC BY 4.0. BoogieMix setup downloads them; they are used unmodified.
"""PANNs CNN14 (AudioSet) for BoogieBox sound profiles. Imports only torch: no librosa or scipy, which
deadlock on Windows when the server starts Python (0.8.105)."""
import torch
import torch.nn as nn
import torch.nn.functional as F

SAMPLE_RATE = 32000
N_FFT = 1024
HOP = 320
EMBEDDING_SIZE = 2048
_AMIN = 1e-10


class ConvBlock(nn.Module):
    def __init__(self, in_channels, out_channels):
        super().__init__()
        self.conv1 = nn.Conv2d(in_channels, out_channels, 3, 1, 1, bias=False)
        self.conv2 = nn.Conv2d(out_channels, out_channels, 3, 1, 1, bias=False)
        self.bn1 = nn.BatchNorm2d(out_channels)
        self.bn2 = nn.BatchNorm2d(out_channels)

    def forward(self, x, pool_size):
        x = F.relu_(self.bn1(self.conv1(x)))
        x = F.relu_(self.bn2(self.conv2(x)))
        return F.avg_pool2d(x, kernel_size=pool_size)


class Cnn14(nn.Module):
    """CNN14 at 32 kHz, 64 mel bins (50 Hz–14 kHz), 527 AudioSet classes."""

    def __init__(self):
        super().__init__()
        # Windowed DFT kernels and the mel matrix, filled from the checkpoint.
        self.register_buffer('conv_real', torch.zeros(N_FFT // 2 + 1, 1, N_FFT))
        self.register_buffer('conv_imag', torch.zeros(N_FFT // 2 + 1, 1, N_FFT))
        self.register_buffer('mel', torch.zeros(N_FFT // 2 + 1, 64))
        self.bn0 = nn.BatchNorm2d(64)
        channels = [1, 64, 128, 256, 512, 1024, 2048]
        for i in range(6):
            setattr(self, f'conv_block{i + 1}', ConvBlock(channels[i], channels[i + 1]))
        self.fc1 = nn.Linear(2048, EMBEDDING_SIZE)
        self.fc_audioset = nn.Linear(2048, 527)

    def load_checkpoint(self, path):
        """Loads the PANNs checkpoint (tensors only, `weights_only`), renaming the front-end tensors."""
        state = torch.load(path, map_location='cpu', weights_only=True)['model']
        renamed = {
            'spectrogram_extractor.stft.conv_real.weight': 'conv_real',
            'spectrogram_extractor.stft.conv_imag.weight': 'conv_imag',
            'logmel_extractor.melW': 'mel',
        }
        state = {renamed.get(k, k): v for k, v in state.items() if not k.startswith('spec_augmenter')}
        self.load_state_dict(state, strict=True)
        return self

    def logmel(self, x):
        """(batch, samples) at 32 kHz -> (batch, frames, 64) log-mel in dB, as torchlibrosa computes it."""
        x = F.pad(x[:, None, :], (N_FFT // 2, N_FFT // 2), mode='reflect')
        real = F.conv1d(x, self.conv_real, stride=HOP)
        imag = F.conv1d(x, self.conv_imag, stride=HOP)
        power = (real ** 2 + imag ** 2).transpose(1, 2)
        return 10.0 * torch.log10(torch.clamp(power @ self.mel, min=_AMIN))

    def forward(self, x):
        """(batch, samples) -> {'embedding': (batch, 2048), 'clipwise_output': (batch, 527)}."""
        x = self.logmel(x)[:, None]
        x = self.bn0(x.transpose(1, 3)).transpose(1, 3)
        for i in range(1, 6):
            x = getattr(self, f'conv_block{i}')(x, (2, 2))
        x = self.conv_block6(x, (1, 1))
        x = torch.mean(x, dim=3)
        x = torch.max(x, dim=2)[0] + torch.mean(x, dim=2)
        embedding = F.relu_(self.fc1(x))
        return {'embedding': embedding, 'clipwise_output': torch.sigmoid(self.fc_audioset(embedding))}
