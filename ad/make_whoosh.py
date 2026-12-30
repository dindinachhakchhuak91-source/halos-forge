"""A whoosh for transitions: noise through a band that sweeps up then down, panned left
to right, swelling to a peak at 0.45 s. 1.5 s, 48 kHz stereo.

    python ad/make_whoosh.py ad/Halos_Whoosh.wav
"""
import sys
import wave

import numpy as np

SR, SECS, PEAK = 48000, 1.5, 0.45
n = int(SR * SECS)
t = np.arange(n) / SR
rng = np.random.default_rng(3)
noise = rng.standard_normal(n)
out = np.zeros(n)
hop, size = 512, 2048
win = np.hanning(size)
fr = np.fft.rfftfreq(size, 1 / SR)
for a in range(0, n - size, hop):
    mid = (a + size / 2) / SR
    # Band center: 250 Hz up to 2.4 kHz at the peak, back down to 400 Hz.
    c = 250 * (2400 / 250) ** (mid / PEAK) if mid < PEAK else 2400 * (400 / 2400) ** ((mid - PEAK) / (SECS - PEAK))
    S = np.fft.rfft(noise[a : a + size] * win)
    S *= np.exp(-((np.log2(fr + 1) - np.log2(c)) ** 2) / (2 * 0.9**2))
    out[a : a + size] += np.fft.irfft(S, size) * win
env = np.where(t < PEAK, (t / PEAK) ** 2.2, np.exp(-(t - PEAK) / 0.28))
env *= np.minimum(1, (SECS - t) / 0.05)
out *= env
pan = np.clip((t / SECS) * 1.4 - 0.2, 0, 1) * np.pi / 2
st = np.vstack([out * np.cos(pan), out * np.sin(pan)])
st *= 0.5 / np.abs(st).max()  # peak -6 dBFS
pcm = (st.T * 32767).astype("<i2")
with wave.open(sys.argv[1], "wb") as w:
    w.setnchannels(2)
    w.setsampwidth(2)
    w.setframerate(SR)
    w.writeframes(pcm.tobytes())
print("wrote", sys.argv[1])
