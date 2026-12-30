"""Composes the Halos ad music: 20 s, 120 BPM, C major (Am - F - C - G), 48 kHz stereo.

Synthesized from scratch (no samples), so it is free to use. Hits are placed on the ad's
moments: logo rings (0.27, 0.6 s), title (1.67 s), drop when the app card lands (4 s),
the three words (15.07 / 15.4 / 15.73 s) and the end logo (17.73 s).

    python ad/make_music.py ad/Halos_Music_raw.wav
    ffmpeg -i ad/Halos_Music_raw.wav -af "acompressor=threshold=-20dB:ratio=3:attack=8:release=150:makeup=2,alimiter=limit=0.85:level=false,loudnorm=I=-14:TP=-1.5:LRA=8" -ar 48000 -c:a pcm_s16le ad/Halos_Music.wav
"""

import sys
import wave

import numpy as np

SR = 48000
BPM = 120
BEAT = 60 / BPM
BAR = 4 * BEAT
DUR = 20.0
N = int(SR * DUR)
rng = np.random.default_rng(7)


def bus():
    return np.zeros((2, N))


drums, bass, pad, arp, lead, fx, verb_send = (bus() for _ in range(7))


def midi(m):
    return 440.0 * 2 ** ((m - 69) / 12)


def tt(secs):
    return np.arange(int(secs * SR)) / SR


def add(b, sig, t0, pan=0.0, gain=1.0):
    """Adds a mono or stereo signal to bus b at time t0 (equal-power pan -1..1)."""
    i = int(round(t0 * SR))
    if i >= N or i < 0:
        return
    if sig.ndim == 1:
        a = (pan + 1) * np.pi / 4
        sig = np.vstack([sig * np.cos(a), sig * np.sin(a)]) * np.sqrt(2)
    n = min(sig.shape[1], N - i)
    b[:, i : i + n] += sig[:, :n] * gain


def env_adsr(n, a, d, s, r, length):
    """Attack/decay/sustain/release envelope; `length` is the held time (seconds)."""
    t = np.arange(n) / SR
    e = np.where(t < a, t / max(a, 1e-4), s + (1 - s) * np.exp(-(t - a) / max(d, 1e-4)))
    rel = t > length
    e[rel] *= np.exp(-(t[rel] - length) / max(r, 1e-4))
    return e


def highpass(x):
    return np.diff(x, prepend=0.0)


def smooth(x, k):
    return np.convolve(x, np.ones(k) / k, mode="same")


# ---------------------------------------------------------------- instruments

def kick():
    t = tt(0.5)
    f = 48 + 120 * np.exp(-t * 28)
    ph = 2 * np.pi * np.cumsum(f) / SR
    body = np.sin(ph) * np.exp(-t * 6.5)
    click = rng.standard_normal(len(t)) * np.exp(-t * 400) * 0.25
    return np.tanh((body + click) * 1.6)


def clap():
    t = tt(0.35)
    n = highpass(smooth(rng.standard_normal(len(t)), 2))
    e = np.zeros(len(t))
    for k, off in enumerate((0.0, 0.011, 0.022)):
        m = t >= off
        e[m] += np.exp(-(t[m] - off) * (140 if k < 2 else 16))
    tone = np.sin(2 * np.pi * 190 * t) * np.exp(-t * 30) * 0.4
    return (n * e * 0.8 + tone) * 0.9


def hat(open_=False):
    t = tt(0.3 if open_ else 0.07)
    n = smooth(highpass(highpass(rng.standard_normal(len(t)))), 2)
    return n * np.exp(-t * (11 if open_ else 70)) * 0.16


def crash(secs=2.0):
    """A soft cymbal: metallic partials plus darkened noise, fading quickly."""
    t = tt(secs)
    n = rng.standard_normal((2, len(t)))
    n = np.vstack([highpass(smooth(n[0], 3)), highpass(smooth(n[1], 3))])
    metal = sum(np.sin(2 * np.pi * f * t) for f in (3150, 4370, 5910, 7230)) * 0.03
    return (n * 0.6 + metal) * np.exp(-t * 3.2) * 0.12


def boom():
    t = tt(2.0)
    f = 38 + 60 * np.exp(-t * 6)
    return np.sin(2 * np.pi * np.cumsum(f) / SR) * np.exp(-t * 1.8)


def saw(f, t, fc, nmax=40, phase=0.0):
    """Band-limited saw, softened above fc (a static low-pass)."""
    out = np.zeros(len(t))
    for k in range(1, nmax + 1):
        if k * f > min(fc * 4, SR / 2 - 1000):
            break
        w = 1 / k / np.sqrt(1 + (k * f / fc) ** 2)
        out += w * np.sin(2 * np.pi * k * f * t + phase * k)
    return out


def bass_note(m, secs):
    t = tt(secs + 0.08)
    f = midi(m)
    s = saw(f, t, 520) * 0.7 + np.sin(2 * np.pi * f * t) * 0.8
    return np.tanh(s * env_adsr(len(t), 0.004, 0.18, 0.6, 0.04, secs) * 1.3) * 0.8


def pad_chord(notes, secs, bright=1600):
    t = tt(secs + 0.9)
    out = np.zeros((2, len(t)))
    for m in notes:
        for i, cents in enumerate((-12, -5, 0, 6, 13)):
            f = midi(m) * 2 ** (cents / 1200)
            v = saw(f, t, bright, nmax=24, phase=rng.uniform(0, 6.28))
            ch = i % 2
            out[ch] += v
            out[1 - ch] += v * 0.35
    e = env_adsr(len(t), 0.35, 1.0, 0.85, 0.5, secs)
    return out * e / (len(notes) * 4)


def pluck(m, secs=0.35, bright=1.0):
    t = tt(secs)
    f = midi(m)
    out = np.zeros(len(t))
    for k in range(1, 18):
        if k * f > 16000:
            break
        out += np.sin(2 * np.pi * k * f * t) / k * np.exp(-t * (4 + k * 2.2 / bright))
    return out * np.minimum(1, t / 0.002) * 0.5


def bell(m, secs=1.2):
    t = tt(secs)
    f = midi(m)
    mod = 2.2 * np.exp(-t * 5) * np.sin(2 * np.pi * f * 2 * t)
    return np.sin(2 * np.pi * f * t + mod) * np.exp(-t * 2.8) * np.minimum(1, t / 0.003) * 0.5


def riser(secs, top=6000):
    """Noise swelling up through a rising band, plus a sweeping tone."""
    t = tt(secs)
    n = rng.standard_normal(len(t))
    spec_out = np.zeros(len(t))
    parts = 24
    size = len(t) // parts
    win = np.hanning(size * 2)
    for p in range(parts - 1):
        a = p * size
        seg = n[a : a + size * 2] * win
        S = np.fft.rfft(seg)
        fr = np.fft.rfftfreq(len(seg), 1 / SR)
        c = 300 * (top / 300) ** (p / (parts - 1))
        S *= np.exp(-((np.log(fr + 1) - np.log(c)) ** 2) / 0.5)
        spec_out[a : a + size * 2] += np.fft.irfft(S, len(seg))
    sweep = np.sin(2 * np.pi * np.cumsum(220 * (8 ** (t / secs))) / SR) * 0.15
    e = (t / secs) ** 2
    return (spec_out / (np.abs(spec_out).max() + 1e-9) * 0.5 + sweep) * e


# ---------------------------------------------------------------- arrangement

CHORDS = {  # pad voicing, bass root, arp tones
    "Am": ([57, 60, 64, 69], 45, [69, 72, 76, 81]),
    "F": ([57, 60, 65, 69], 41, [65, 69, 72, 77]),
    "C": ([55, 60, 64, 67], 48, [67, 72, 76, 79]),
    "G": ([55, 59, 62, 67], 43, [67, 71, 74, 79]),
}
BARS = ["Am", "F", "Am", "F", "C", "G", "Am", "F", "G", "C"]
kicks = []


def bar_t(b, beat=0.0):
    return b * BAR + beat * BEAT


# Intro (bar 0): soft pad, sparse arp, bells on the logo rings and title.
pv, root, tones = CHORDS["Am"]
add(pad, pad_chord(pv, BAR, bright=900), 0.0, gain=0.8)
for i in range(8):
    add(arp, pluck(tones[i % 4], 0.4, bright=0.5), bar_t(0, i * 0.5), pan=-0.3 + 0.2 * (i % 4), gain=0.45)
add(lead, bell(76), 0.27, pan=-0.2, gain=0.7)
add(lead, bell(81), 0.6, pan=0.2, gain=0.7)
add(lead, bell(88, 2.0), 1.67, gain=0.6)
add(fx, boom(), 1.67, gain=0.18)

# Build (bar 1): pad F, 16th arp, offbeat hats, snare roll and riser into the drop.
pv, root, tones = CHORDS["F"]
add(pad, pad_chord(pv, BAR, bright=1300), bar_t(1), gain=0.9)
for i in range(16):
    add(arp, pluck(tones[[0, 1, 2, 3, 2, 1, 2, 3][i % 8]], 0.3), bar_t(1, i * 0.25), pan=0.35 * np.sin(i), gain=0.5)
for i in range(4):
    add(drums, hat(), bar_t(1, i + 0.5), pan=0.25, gain=0.8)
for i in range(2):
    kicks.append(bar_t(1, i * 2))
roll = [3.0 + k * 0.25 for k in range(4)] + [3.5 + k * 0.125 for k in range(4)]
for k, b in enumerate(roll):
    add(drums, clap(), bar_t(1, b), gain=0.25 + 0.07 * k)
add(fx, riser(BAR), bar_t(1), gain=0.5)

# Main groove (bars 2-7), drop on bar 2 when the app card lands.
MELODY = {  # bar -> 8th-note slots (midi or None)
    4: [76, None, 79, None, 81, 79, 76, None],
    5: [74, None, 79, None, 83, 81, 79, None],
    6: [84, None, 83, 81, 76, None, None, None],
    7: [77, None, 81, None, 84, None, 81, 79],
}
for b in range(2, 8):
    name = BARS[b]
    pv, root, tones = CHORDS[name]
    add(pad, pad_chord(pv, BAR), bar_t(b), gain=1.0)
    for beat in range(4):
        kicks.append(bar_t(b, beat))
        add(drums, hat(), bar_t(b, beat + 0.5), pan=0.25, gain=1.0)
        add(drums, hat(), bar_t(b, beat + 0.75), pan=-0.2, gain=0.45)
    for beat in (1, 3):
        add(drums, clap(), bar_t(b, beat), gain=0.75)
        add(verb_send, clap(), bar_t(b, beat), gain=0.25)
    add(drums, hat(True), bar_t(b, 3.5), pan=0.3, gain=0.8)
    for e8 in range(8):
        m = root + (12 if e8 % 2 else 0)
        add(bass, bass_note(m, 0.22), bar_t(b, e8 * 0.5), gain=0.9)
    for i in range(16):
        add(arp, pluck(tones[[0, 1, 2, 3, 2, 1, 2, 3][i % 8]], 0.3), bar_t(b, i * 0.25), pan=0.35 * np.sin(i), gain=0.4)
    for slot, m in enumerate(MELODY.get(b, [])):
        if m is None:
            continue
        p = pluck(m, 0.9, bright=1.8) + bell(m + 12, 0.9) * 0.25
        add(lead, p, bar_t(b, slot * 0.5), gain=0.75)
        add(lead, p, bar_t(b, slot * 0.5) + 0.375, pan=0.4, gain=0.22)  # dotted-8th echo
for t0 in (bar_t(2), bar_t(6)):
    add(fx, crash(), t0, gain=1.0)
add(fx, boom(), bar_t(2), gain=0.5)

# Words: three stabs on "Fast." "Light." "AI-native.", then a short break.
pv, root, tones = CHORDS["G"]
for t0, up in ((15.067, 0), (15.4, 2), (15.733, 5)):
    for m in tones:
        add(lead, pluck(m + up, 0.5, bright=2.0), t0, gain=0.4)
    add(drums, kick(), t0, gain=0.9)
    add(drums, clap(), t0, gain=0.55)
    add(bass, bass_note(root + up, 0.28), t0, gain=0.9)
add(pad, pad_chord(pv, 1.7, bright=1500), 16.0, gain=1.0)
add(fx, riser(1.73, top=8000), 16.0, gain=0.55)
for i in range(7):
    add(arp, pluck(tones[[0, 1, 2, 3, 2, 1, 2][i]], 0.3), 16.0 + i * 0.25, pan=0.35 * np.sin(i), gain=0.45)
for i in range(3):
    add(drums, hat(), 16.0 + i * 0.5 + 0.25, pan=0.25, gain=0.8)
for k, b in enumerate([16.75 + j * 0.125 for j in range(8)]):
    add(drums, clap(), b, gain=0.2 + 0.05 * k)
add(bass, bass_note(root, 1.6), 16.0, gain=0.6)

# Ending: the end logo (17.73 s) resolves on C with a crash, then rings out.
pv, root, tones = CHORDS["C"]
END = 17.733
add(pad, pad_chord(pv + [72], 2.3, bright=2000), END, gain=1.1)
add(bass, bass_note(root - 12, 2.0), END, gain=0.9)
add(drums, kick(), END, gain=1.0)
add(fx, crash(2.3), END, gain=0.8)
add(fx, boom(), END, gain=0.6)
for k, m in enumerate([79, 84, 88, 91]):
    add(lead, bell(m, 2.0), END + k * 0.125, pan=-0.3 + 0.2 * k, gain=0.45)

for t0 in kicks:
    add(drums, kick(), t0, gain=1.0)

# ---------------------------------------------------------------- mix

# Sidechain: pad, bass and arp duck under each kick (the "pumping" of modern pop).
t = np.arange(N) / SR
duck = np.ones(N)
for k in sorted(kicks + [15.067, 15.4, 15.733, END]):
    m = t >= k
    duck[m] = np.minimum(duck[m], 1 - 0.55 * np.exp(-(t[m] - k) / 0.11))

# Convolution reverb: 1.8 s of decaying, darkened stereo noise.
ir_t = np.arange(int(1.8 * SR)) / SR
ir = rng.standard_normal((2, len(ir_t))) * np.exp(-ir_t * 3.6)
ir = np.vstack([smooth(ir[0], 6), smooth(ir[1], 6)])
ir[:, : int(0.012 * SR)] = 0  # pre-delay
ir /= np.sqrt((ir**2).sum(axis=1, keepdims=True))

send = pad * 0.35 + arp * 0.5 + lead * 0.6 + verb_send + fx * 0.3
size = 1 << int(np.ceil(np.log2(N + ir.shape[1])))
wet = np.vstack([np.fft.irfft(np.fft.rfft(send[c], size) * np.fft.rfft(ir[c], size), size)[:N] for c in range(2)])

mix = drums * 0.9 + bass * 0.75 * duck + pad * 0.5 * duck + arp * 0.42 * duck + lead * 0.5 + fx * 0.7 + wet * 0.5
mix -= mix.mean(axis=1, keepdims=True)
mix = mix / (np.abs(mix).max() + 1e-9) * 0.7  # headroom; ffmpeg compresses and limits it

pcm = (np.clip(mix.T, -1, 1) * 32767).astype("<i2")
with wave.open(sys.argv[1], "wb") as w:
    w.setnchannels(2)
    w.setsampwidth(2)
    w.setframerate(SR)
    w.writeframes(pcm.tobytes())
print("wrote", sys.argv[1], f"{N / SR:.1f} s")
