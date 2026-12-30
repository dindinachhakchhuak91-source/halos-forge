//! Times as agents write them: frames (`48`), seconds (`"2s"`, `"1.5s"`,
//! `{"seconds": 1.5}`) or timecode (`"00:00:01:12"`).

use halos_core::{Frame, FrameRate};
use serde_json::{Value, json};

pub fn parse(v: &Value, rate: FrameRate) -> Result<Frame, String> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.round() as i64)).ok_or_else(|| format!("bad time {v}")),
        Value::Object(o) => {
            if let Some(s) = o.get("seconds").and_then(Value::as_f64) {
                Ok(rate.seconds_to_frames(s))
            } else if let Some(f) = o.get("frames").and_then(Value::as_f64) {
                Ok(f.round() as Frame)
            } else {
                Err(format!("bad time {v}: use frames, \"1.5s\", {{\"seconds\":1.5}} or \"HH:MM:SS:FF\""))
            }
        }
        Value::String(s) => parse_str(s.trim(), rate),
        _ => Err(format!("bad time {v}")),
    }
}

fn parse_str(s: &str, rate: FrameRate) -> Result<Frame, String> {
    let bad = || format!("bad time \"{s}\": use frames, \"1.5s\" or \"HH:MM:SS:FF\"");
    if let Some(sec) = s.strip_suffix('s') {
        return sec.trim().parse::<f64>().map(|x| rate.seconds_to_frames(x)).map_err(|_| bad());
    }
    if s.contains(':') {
        let parts: Vec<i64> = s.split(':').map(|p| p.parse::<i64>()).collect::<Result<_, _>>().map_err(|_| bad())?;
        let base = rate.timecode_base();
        let (h, m, sec, f) = match parts.as_slice() {
            [h, m, s, f] => (*h, *m, *s, *f),
            [m, s, f] => (0, *m, *s, *f),
            [s, f] => (0, 0, *s, *f),
            _ => return Err(bad()),
        };
        // Timecode counts whole seconds of `base` frames (non-drop).
        let whole = ((h * 60 + m) * 60 + sec) * base + f;
        return Ok(if base as f64 == rate.as_f64() { whole } else { rate.seconds_to_frames(whole as f64 / base as f64) });
    }
    s.parse::<f64>().map(|f| f.round() as Frame).map_err(|_| bad())
}

/// A time for output: frames, seconds and timecode.
pub fn show(at: Frame, rate: FrameRate) -> Value {
    json!({ "frame": at, "seconds": (rate.frames_to_seconds(at) * 1000.0).round() / 1000.0, "timecode": rate.timecode(at) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_of_writing_a_time() {
        let r = FrameRate::FPS_30;
        assert_eq!(parse(&json!(45), r), Ok(45));
        assert_eq!(parse(&json!("1.5s"), r), Ok(45));
        assert_eq!(parse(&json!({"seconds": 2}), r), Ok(60));
        assert_eq!(parse(&json!("00:00:01:15"), r), Ok(45));
        assert_eq!(parse(&json!("01:15"), r), Ok(45));
        assert_eq!(parse(&json!("12"), r), Ok(12));
        assert!(parse(&json!("soon"), r).is_err());
    }
}
