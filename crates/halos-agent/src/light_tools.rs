//! Advance Lighting's AI-made normal maps (`make_light_map`): the model looks at a clip's
//! picture or video, and the map it makes becomes the surface the light falls on. The
//! Inspector's Make Map button does it here too.

use halos_audio::measure::Work;
use halos_core::{ClipSource, Edit, Id, LightMap, MediaItem, MediaKind, Param};
use halos_effects::light::{self, Availability, Quality, p};
use halos_normals::{Job, Part};
use serde_json::{Value, json};

use crate::Host;
use crate::sound_tools::{Answer, Slow};
use crate::tools::{ToolDef, apply, b, clip_of, get, new_effect, rate, s, seq, tool};

pub const NAME: &str = "make_light_map";

pub fn list() -> Vec<ToolDef> {
    vec![tool(
        NAME,
        "Makes an AI normal map of a clip's picture or video for Advance Lighting, so that the light follows the true shapes in it (faces, folds, rooms) and not only its outline. Adds the Advance Lighting effect if the clip has none (set the light itself with set_light, before or after), sets its quality, and adds the map to the project. `quality`: high (default; needs a graphics card with 2 GB of its own) or detailed (sharper and slower; 4 GB); describe topic lighting says what this computer can run. Only for clips of a picture or video: text, shapes and solids are lit well by standard. A picture takes some seconds; a video has every frame of the clip looked at, which takes minutes (high about half a second per frame, detailed some seconds), so trim the clip first. The same clip is made only once. The first time the AI model has to be downloaded: the reply then says how big it is; ask the user, and call again with download:true only if they agree. E.g. {\"clip\":\"Hero\",\"quality\":\"high\"}.",
        json!({ "clip": s("Clip id, or its unique name"), "quality": json!({ "type": "string", "enum": ["high", "detailed"] }), "download": b("The user agreed to download the AI model") }),
        &["clip"],
    )]
}

/// What a clip's map would be made from, or why there can't be one.
pub fn job(h: &dyn Host, clip: &halos_core::Clip, q: Quality) -> Result<Job, String> {
    let ClipSource::Media(id) = clip.source else { return Err("only clips of a picture or video have AI maps; standard lights this one well".into()) };
    let m = h.project().media(id).filter(|m| m.kind != MediaKind::Audio).ok_or("the clip has no picture")?;
    let (w, ht) = if m.width > 0 && m.height > 0 {
        (m.width, m.height)
    } else {
        let p = halos_media::probe(&m.path)?;
        (p.width, p.height)
    };
    let part = (m.kind == MediaKind::Video).then(|| {
        let r = rate(h);
        let sec = |f: i64| f as f64 * r.den as f64 / r.num as f64;
        let from = clip.source_in.max(0);
        let to = clip.source_out().max(from + 1);
        // More than 30 a second is no better to look at, and takes twice as long.
        let half = if r.as_f64() > 31.0 { 2 } else { 1 };
        Part { start: sec(from), seconds: sec(to - from), rate: (r.num as i64, r.den as i64 * half) }
    });
    Ok(Job { source: m.path.clone(), quality: q as usize, width: w, height: ht, part })
}

/// Does the effect have a map for quality `q` that covers all of the clip?
pub fn has_map(h: &dyn Host, clip: &halos_core::Clip, text: &str, q: Quality) -> bool {
    let Some(map) = halos_core::light_map(h.project(), text).filter(|m| m.suits(q as usize as f32)) else { return false };
    let (Some(_), Ok(Job { part: Some(part), .. })) = (map.made, job(h, clip, q)) else { return true };
    let long = h.project().media(map.media).and_then(|m| m.duration_secs).unwrap_or(0.0);
    // Two frames more or less don't show.
    let slack = 2.0 * part.rate.1 as f64 / part.rate.0 as f64;
    part.start >= map.start - slack && part.start + part.seconds <= map.start + long + slack
}

/// The program that makes maps: Halos itself, started once more.
fn engine() -> Result<std::path::PathBuf, String> {
    std::env::current_exe().map_err(|e| e.to_string())
}

pub fn begin(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    let clip = clip_of(h, args, "clip")?;
    let q = match get(args, "quality").and_then(Value::as_str) {
        None => Quality::High,
        Some(t) => *[Quality::High, Quality::Detailed].iter().find(|q| q.name().eq_ignore_ascii_case(t)).ok_or("`quality` is high or detailed (standard needs no map)")?,
    };
    let job = job(h, &clip, q)?;
    match light::availability(q) {
        Availability::NeedsGpu(n) => return Err(format!("{n} Use quality standard here.")),
        Availability::NeedsModel(_) if get(args, "download").and_then(Value::as_bool) != Some(true) => {
            return Err(format!("{} needs its AI model first: a download of {} MB, once, from huggingface.co and nuget.org (Metric3D v2 and Microsoft's ONNX Runtime). Ask the user, then call again with download:true", q.name(), halos_normals::to_download(q) / 1_000_000));
        }
        _ => {}
    }
    let (sequence, id) = (seq(h).id, clip.id);
    Ok(Answer::Later(Slow {
        run: Box::new(move |w: &Work| {
            // The download is the first half of the bar when there is one.
            let from = if halos_normals::to_download(q) > 0 { 0.5 } else { 0.0 };
            halos_normals::install(q, &|v| w.at(v * from))?;
            let map = halos_normals::make(&engine()?, &job, &|v| w.at(from + v * (1.0 - from)))?;
            Ok(Box::new(move |h: &mut dyn Host| attach(h, sequence, id, q, &job, &map)))
        }),
    }))
}

/// Gives the clip its finished map. It may have been changed in the meantime.
fn attach(h: &mut dyn Host, sequence: Id, clip: Id, q: Quality, job: &Job, file: &std::path::Path) -> Result<Value, String> {
    if seq(h).id != sequence
        && let Some(i) = h.project().sequences.iter().position(|s| s.id == sequence)
    {
        h.use_sequence(i);
    }
    let mut c = seq(h).find_clip(clip).map(|(_, c)| c.clone()).ok_or("the clip is gone; its map is kept for when it is asked for again")?;
    let path = file.to_string_lossy().into_owned();
    let media = match h.project().media.iter().find(|m| m.path == path) {
        Some(m) => m.id,
        None => {
            let from = match c.source {
                ClipSource::Media(id) => h.project().media(id),
                _ => None,
            };
            // Beside what it was made from, under a name that says so.
            let (name, folder) = from.map_or(("Clip".to_string(), String::new()), |m| (m.name.clone(), m.bin.clone()));
            let kind = if job.part.is_some() { MediaKind::Video } else { MediaKind::Image };
            let mut m = MediaItem::new(format!("{name} light map ({})", q.name()), path, kind, folder);
            // As big as its source, whatever its own size: it has to lie on it exactly.
            (m.width, m.height) = (job.width, job.height);
            if let Some(p) = job.part {
                m.duration_secs = Some(job.pictures() as f64 * p.rate.1 as f64 / p.rate.0 as f64);
                m.fps = p.rate.0 as f64 / p.rate.1 as f64;
            }
            m.probed = true;
            let id = m.id;
            h.project_mut().media.push(m);
            id
        }
    };
    if !c.effects.iter().any(|e| e.kind == light::ID) {
        c.effects.push(new_effect(light::ID, None).expect("in the catalog"));
    }
    let n = c.effects.iter().position(|e| e.kind == light::ID).expect("just made sure");
    let fx = &mut c.effects[n];
    fx.text = LightMap { media, made: Some(q as u8), start: job.part.map_or(0.0, |p| p.start) }.text();
    fx.params[p::QUALITY] = Param::new(q as usize as f32);
    // Maps made here have green up.
    fx.params[p::FLIP] = Param::new(0.0);
    apply(h, Edit::ReplaceClip { clip: c })?;
    let name = h.project().media(media).map(|m| m.name.clone());
    Ok(json!({ "effect": n, "quality": q.name().to_lowercase(), "map": name, "pictures": job.pictures(), "next": "place the light with set_light, then check with snapshot" }))
}

pub fn call(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    match begin(h, args)? {
        Answer::Now(v) => Ok(v),
        Answer::Later(s) => (s.run)(&Work::default())?(h),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Session, tools};

    fn session() -> (Session, String) {
        let mut h = Session::default();
        let mut m = MediaItem::new("hero.mp4", "hero.mp4", MediaKind::Video, "Shots");
        (m.duration_secs, m.width, m.height) = (Some(20.0), 1920, 1080);
        h.project.media.push(m);
        let id = tools::call(&mut h, "add_media_clip", &json!({ "media": "hero.mp4", "start": 0, "source_in": "5s", "duration": "4s", "with_audio": false })).unwrap()["id"].as_str().unwrap().to_string();
        (h, id)
    }

    fn clip(h: &Session) -> halos_core::Clip {
        h.project.sequences[0].tracks.iter().flat_map(|t| &t.clips).next().unwrap().clone()
    }

    #[test]
    fn an_agent_is_told_what_a_map_needs_before_anything_is_downloaded() {
        let (mut h, id) = session();
        assert!(tools::list().iter().any(|t| t.name == NAME));
        if !light::availability(Quality::High).ready() {
            let e = tools::call(&mut h, NAME, &json!({ "clip": id })).unwrap_err();
            assert!(e.contains("graphics card") || e.contains("download:true") && e.contains("MB"), "{e}");
        }
        assert!(tools::call(&mut h, NAME, &json!({ "clip": id, "quality": "standard" })).unwrap_err().contains("needs no map"));
        let t = tools::call(&mut h, "add_solid", &json!({ "color": [9, 9, 9], "start": "9s", "duration": "1s" })).unwrap()["id"].clone();
        assert!(tools::call(&mut h, NAME, &json!({ "clip": t })).unwrap_err().contains("standard lights this one well"));
        assert!(clip(&h).effects.is_empty(), "nothing was changed");
    }

    #[test]
    fn a_finished_map_covers_the_clip_and_belongs_to_its_quality() {
        let (mut h, id) = session();
        let c = clip(&h);
        let job = job(&h, &c, Quality::High).unwrap();
        let part = job.part.unwrap();
        assert!((part.start - 5.0).abs() < 1e-6 && (part.seconds - 4.0).abs() < 1e-6, "only the part that is used: {part:?}");
        let sequence = h.project.sequences[0].id;
        let r = attach(&mut h, sequence, c.id, Quality::High, &job, std::path::Path::new("map.mp4")).unwrap();
        assert_eq!(r["quality"], "high");
        let fx = |h: &Session| clip(h).effects[0].clone();
        let map = halos_core::light_map(&h.project, &fx(&h).text).unwrap();
        let m = h.project.media(map.media).unwrap();
        assert_eq!((map.made, map.start, m.bin.as_str(), m.width, m.probed), (Some(1), 5.0, "Shots", 1920, true));
        assert!(has_map(&h, &clip(&h), &fx(&h).text, Quality::High) && !has_map(&h, &clip(&h), &fx(&h).text, Quality::Detailed));
        // The reply of set_light says so, and that another quality has none yet.
        let r = tools::call(&mut h, "set_light", &json!({ "clip": id, "x": 10 })).unwrap();
        assert_eq!((r["surface"].as_str(), r["lighting"]["drawn_as"].as_str()), (Some("normal map"), Some("high")));
        let r = tools::call(&mut h, "set_light", &json!({ "clip": id, "quality": "detailed" })).unwrap();
        assert_eq!((r["surface"].as_str(), r["lighting"]["drawn_as"].as_str()), (Some("from the picture"), Some("standard")));
        assert!(r["lighting"]["note"].is_string());
        // Half of the clip still has its map; a longer one doesn't.
        let mut c = clip(&h);
        (c.source_in, c.duration) = (c.source_in + 30, c.duration / 2);
        assert!(has_map(&h, &c, &fx(&h).text, Quality::High));
        c.duration *= 8;
        assert!(!has_map(&h, &c, &fx(&h).text, Quality::High));
        // The same map again adds nothing to the project; undo takes the effect away.
        let n = h.project.media.len();
        attach(&mut h, sequence, c.id, Quality::High, &job, std::path::Path::new("map.mp4")).unwrap();
        assert_eq!(h.project.media.len(), n);
    }
}
