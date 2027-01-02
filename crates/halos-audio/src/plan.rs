//! What is heard when: the audio clips of a sequence as parts of one mix. Export hands
//! them to FFmpeg; playback and the AI's `audio_levels` mix them here (see [`crate::mix`]).

use halos_core::{Clip, ClipSource, Frame, MediaItem, Sequence, TrackKind};

/// One audio clip's part in the mix.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AudioPart {
    pub path: String,
    /// Where to start reading the file (seconds).
    pub source_secs: f64,
    /// How long it plays (seconds).
    pub secs: f64,
    /// When it starts in the exported video (milliseconds).
    pub delay_ms: f64,
    pub volume_db: f32,
    /// Volume keyframes: (seconds from where this part starts, dB), in order.
    pub gain: Vec<(f64, f32)>,
    /// Playback speed in percent.
    pub speed: f32,
    /// Fades at the start and end, in seconds of the file.
    pub fade_in: f64,
    pub fade_out: f64,
    /// The clip's audio effects as an FFmpeg filter chain ("" = none).
    pub filter: String,
}

/// The clip's audio effects (EQ, compressor, reverb...) as an FFmpeg filter chain, run on
/// the file's sound both when playing and when exporting.
pub fn effect_filter(clip: &Clip) -> String {
    let mut f: Vec<String> = Vec::new();
    for e in clip.effects.iter().filter(|e| e.enabled) {
        let p = |i: usize, d: f32| e.params.get(i).map_or(d, |p| p.value);
        let amp = |db: f32| 10f32.powf(db / 20.0);
        match e.kind.as_str() {
            "audio_eq" => {
                let (lo, mid, hi) = (p(0, 0.0), p(1, 0.0), p(2, 0.0));
                f.push(format!("bass=g={lo:.2}:f=120,equalizer=f=1200:t=q:w=0.8:g={mid:.2},treble=g={hi:.2}:f=7000"));
            }
            "audio_compressor" => f.push(format!(
                "acompressor=threshold={:.5}:ratio={:.2}:attack=8:release=160:makeup={:.4}",
                amp(p(0, -20.0)).clamp(0.001, 1.0),
                p(1, 3.0).clamp(1.0, 20.0),
                amp(p(2, 3.0)).clamp(1.0, 64.0)
            )),
            "audio_limiter" => f.push(format!("alimiter=limit={:.4}:level=0:latency=1", amp(p(0, -1.0)).clamp(0.0625, 1.0))),
            "audio_gate" => f.push(format!("agate=threshold={:.6}:ratio=9:range=0.003:attack=5:release=180", amp(p(0, -45.0)).clamp(0.0, 1.0))),
            "audio_filter" => {
                if p(0, 80.0) >= 1.0 {
                    f.push(format!("highpass=f={:.0}", p(0, 80.0)));
                }
                if p(1, 20_000.0) < 20_000.0 {
                    f.push(format!("lowpass=f={:.0}", p(1, 20_000.0).max(20.0)));
                }
            }
            "audio_delay" => {
                let (ms, fb) = (p(0, 300.0).clamp(10.0, 2000.0), (p(1, 35.0) / 100.0).clamp(0.01, 0.9));
                let n = (1..=4).map(|i| (format!("{:.0}", ms * i as f32), format!("{:.3}", fb.powi(i).max(0.001)))).collect::<Vec<_>>();
                f.push(format!("aecho=1:1:{}:{}", n.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join("|"), n.iter().map(|x| x.1.as_str()).collect::<Vec<_>>().join("|")));
            }
            "audio_reverb" => {
                // Many short, uneven echoes that die away blend into a room.
                let (mix, size) = ((p(0, 30.0) / 100.0).clamp(0.0, 1.0), 0.4 + p(1, 50.0) / 100.0 * 1.6);
                let taps: Vec<f32> = [23.0, 37.0, 53.0, 71.0, 97.0, 127.0, 163.0, 211.0, 271.0, 347.0].iter().map(|t| t * size).collect();
                let decays: Vec<String> = (0..taps.len()).map(|i| format!("{:.3}", (mix * 0.5 * 0.8f32.powi(i as i32)).max(0.001))).collect();
                f.push(format!("aecho=1:0.9:{}:{}", taps.iter().map(|t| format!("{t:.0}")).collect::<Vec<_>>().join("|"), decays.join("|")));
            }
            "audio_denoise" => f.push(format!("afftdn=nr={:.2}:nf=-35:tn=1", p(0, 12.0).clamp(0.01, 97.0))),
            "audio_voice" => {
                let k = (p(0, 60.0) / 100.0).clamp(0.0, 1.0);
                f.push(format!("highpass=f=85,equalizer=f=300:t=q:w=1:g={:.2},equalizer=f=3500:t=q:w=0.9:g={:.2},acompressor=threshold=0.1:ratio={:.2}:attack=8:release=160:makeup={:.3}", -3.0 * k, 4.0 * k, 1.0 + 2.5 * k, 1.0 + 0.8 * k));
            }
            _ => {}
        }
    }
    f.join(",")
}

/// Volume and fades set by a clip's Gain and Fade effects: dB, seconds in, seconds out.
fn level_effects(clip: &Clip) -> (f32, f64, f64) {
    let mut out = (0.0, 0.0f64, 0.0f64);
    for e in clip.effects.iter().filter(|e| e.enabled) {
        let p = |i: usize| e.params.get(i).map_or(0.0, |p| p.value);
        match e.kind.as_str() {
            "audio_gain" => out.0 += p(0),
            "audio_fade" => {
                out.1 = out.1.max(p(0).max(0.0) as f64);
                out.2 = out.2.max(p(1).max(0.0) as f64);
            }
            _ => {}
        }
    }
    out
}

impl AudioPart {
    /// The ffmpeg `volume` filter: a constant, or the keyframed gain over time
    /// (straight lines in dB between keys, held before the first and after the last).
    pub fn volume_filter(&self) -> String {
        let mut fades = String::new();
        if self.fade_in > 0.0 {
            fades += &format!(",afade=t=in:curve=qsin:st=0:d={:.4}", self.fade_in);
        }
        if self.fade_out > 0.0 {
            fades += &format!(",afade=t=out:curve=qsin:st={:.4}:d={:.4}", (self.secs - self.fade_out).max(0.0), self.fade_out);
        }
        if self.gain.is_empty() {
            return format!("volume={:.2}dB{fades}", self.volume_db);
        }
        let k = &self.gain;
        let mut db = format!("{:.3}", k[k.len() - 1].1);
        for w in k.windows(2).rev() {
            let ((t0, d0), (t1, d1)) = (w[0], w[1]);
            let span = (t1 - t0).max(1e-6);
            db = format!("if(lt(t,{t1:.4}),{d0:.3}+({:.3})*(t-{t0:.4})/{span:.4},{db})", d1 - d0);
        }
        db = format!("if(lt(t,{:.4}),{:.3},{db})", k[0].0, k[0].1);
        format!("volume=volume='pow(10,({db}+{:.3})/20)':eval=frame{fades}", self.volume_db)
    }
}

/// The audio clips heard between `from` and `to` (enabled tracks; solo respected).
pub fn audio_parts(seq: &Sequence, media: &[MediaItem], from: Frame, to: Frame) -> Vec<AudioPart> {
    let rate = seq.rate;
    let audio: Vec<_> = seq.tracks.iter().filter(|t| t.kind == TrackKind::Audio && t.enabled).collect();
    let any_solo = audio.iter().any(|t| t.solo);
    let mut parts = Vec::new();
    for t in audio.into_iter().filter(|t| !any_solo || t.solo) {
        for (i, c) in t.clips.iter().enumerate().filter(|(_, c)| !c.disabled) {
            let ClipSource::Media(id) = &c.source else { continue };
            let Some(m) = media.iter().find(|m| m.id == *id) else { continue };
            // A transition on a cut crossfades: both clips play on past it for half of
            // it. At a free edge it fades the clip in or out.
            let touch = |j: Option<usize>, start: bool| j.and_then(|j| t.clips.get(j)).filter(|o| if start { o.end() == c.start } else { o.start == c.end() });
            // (The halves of a split clip are one sound: fading it into itself would swell.)
            let prev = touch(i.checked_sub(1), true).filter(|p| !c.continues(p));
            let next = touch(Some(i + 1), false).filter(|n| !n.continues(c));
            let cross = |tr: Option<&halos_core::Transition>, o: Option<&Clip>| match (tr, o) {
                (Some(tr), Some(o)) => (tr.duration.min(2 * o.duration.min(c.duration)), true),
                (Some(tr), None) => (tr.duration.min(c.duration), false),
                _ => (0, false),
            };
            let (joined_in, joined_out) = (touch(i.checked_sub(1), true).is_some() && prev.is_none(), touch(Some(i + 1), false).is_some() && next.is_none());
            let (din, xin) = if joined_in { (0, false) } else { cross(c.trans_in.as_ref().or(prev.and_then(|p| p.trans_out.as_ref())), prev) };
            let (dout, xout) = if joined_out { (0, false) } else { cross(c.trans_out.as_ref().or(next.and_then(|n| n.trans_in.as_ref())), next) };
            // Only as early as the file has sound.
            let room = (c.source_in as f64 / c.speed_factor()).floor() as Frame;
            let early = if xin { (din / 2).min(room) } else { 0 };
            let late = if xout { dout - dout / 2 } else { 0 };
            let (cs, ce) = (c.start - early, c.end() + late);
            let (a, b) = (cs.max(from), ce.min(to));
            if b <= a {
                continue;
            }
            let speed = if c.speed > 0.0 { c.speed } else { 100.0 };
            let (gain_fx, fade_in_fx, fade_out_fx) = level_effects(c);
            let file = |frames: Frame| rate.frames_to_seconds(frames) * speed as f64 / 100.0;
            // Fades that start before, or end after, the range keep what's left of them.
            let fade_in = (file(if xin { early + din - din / 2 } else { din }).max(fade_in_fx * speed as f64 / 100.0) - file(a - cs)).max(0.0);
            let fade_out = (file(if xout { late + dout / 2 } else { dout }).max(fade_out_fx * speed as f64 / 100.0) - file(ce - b)).max(0.0);
            let into = (a - c.start) as f64 * speed as f64 / 100.0;
            parts.push(AudioPart {
                path: m.path.clone(),
                source_secs: rate.frames_to_seconds(c.source_in) + (c.source_part as f64 + into) / rate.as_f64(),
                secs: rate.frames_to_seconds(b - a) * speed as f64 / 100.0,
                delay_ms: rate.frames_to_seconds(a - from) * 1000.0,
                volume_db: c.volume_db + gain_fx,
                gain: {
                    let mut g: Vec<(f64, f32)> = c.gain_keys.iter().map(|k| (rate.frames_to_seconds(k.at) * speed as f64 / 100.0 - into / rate.as_f64(), k.db)).collect();
                    g.sort_by(|a, b| a.0.total_cmp(&b.0));
                    g
                },
                speed,
                fade_in,
                fade_out,
                filter: effect_filter(c),
            });
        }
    }
    parts
}

impl AudioPart {
    /// When the part starts in the mix, in seconds.
    pub fn start_secs(&self) -> f64 {
        self.delay_ms / 1000.0
    }

    /// How long it lasts in the mix, in seconds (its file plays faster or slower).
    pub fn mix_secs(&self) -> f64 {
        self.secs / self.rate()
    }

    /// File seconds per mix second.
    pub fn rate(&self) -> f64 {
        if self.speed > 0.0 { self.speed as f64 / 100.0 } else { 1.0 }
    }

    /// Volume in dB `into` file-seconds after the part starts: the clip volume plus its
    /// keyframes (straight lines in dB between keys, held before the first and after the
    /// last), the same curve [`AudioPart::volume_filter`] gives FFmpeg.
    pub fn gain_db(&self, into: f64) -> f32 {
        let k = &self.gain;
        let keyed = match k.iter().position(|&(t, _)| t > into) {
            _ if k.is_empty() => 0.0,
            Some(0) => k[0].1,
            None => k[k.len() - 1].1,
            Some(i) => {
                let ((t0, d0), (t1, d1)) = (k[i - 1], k[i]);
                d0 + (d1 - d0) * ((into - t0) / (t1 - t0).max(1e-6)) as f32
            }
        };
        let mut fade = 1.0f64;
        for (d, t) in [(self.fade_in, into), (self.fade_out, self.secs - into)] {
            if d > 0.0 && t < d {
                fade *= (t.max(0.0) / d * std::f64::consts::FRAC_PI_2).sin();
            }
        }
        keyed + self.volume_db + if fade < 1.0 { (20.0 * fade.max(1e-6).log10()) as f32 } else { 0.0 }
    }
}
