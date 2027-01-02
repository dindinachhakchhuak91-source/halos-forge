//! Halos Encore, all AI models of Halos, as the AI tools and the app's window see it
//! (`encore`): which there are, which are on this computer, which one works now, and getting
//! one. Using one is the matter of its own tool.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use halos_audio::measure::Work;
use halos_audio::speech;
use halos_effects::light::{self, Availability, Quality};
use halos_encore::Part;
use serde_json::{Value, json};

use crate::Host;
use crate::sound_tools::{Answer, Slow};
use crate::tools::{ToolDef, b, get, tool};

pub const NAME: &str = "encore";

pub fn list() -> Vec<ToolDef> {
    vec![tool(
        NAME,
        "Halos Encore: all AI models built into Halos, one for each thing. Without arguments it lists them: what each does (`does`), the tool that uses it (`used_by`), whether it is on this computer (`ready`), how much there is to download (`download_mb`), how far a download is that the user or you started (`downloading_percent`) or why it failed (`download_failed`), why it can't run here (`needs`), and which one works right now (`awake`; null = all are closed and use nothing). Only the one in use is awake, one at a time, so it has the whole computer; others asked for meanwhile wait for their turn, and each closes completely when its work is done. You don't start or stop them: just call the tool that uses one. To get one ahead of time: `part` with download:true, only if the user agreed to the download (once, then it works without the internet). E.g. {} or {\"part\":\"voice_changer\",\"download\":true}.",
        json!({ "part": json!({ "type": "string", "enum": Part::ALL.map(Part::id), "description": "Only this one" }), "download": b("The user agreed to download it") }),
        &[],
    )]
}

fn quality(p: Part) -> Quality {
    if p == Part::LightDetailed { Quality::Detailed } else { Quality::High }
}

fn model(p: Part) -> speech::Model {
    speech::MODELS[(p == Part::WordsBest) as usize]
}

/// Bytes still to download before it can be used.
pub fn to_download(p: Part) -> u64 {
    match p {
        Part::Light | Part::LightDetailed => halos_normals::to_download(quality(p)),
        Part::Rotoscope => halos_roto::to_download(),
        Part::Words | Part::WordsBest => if model(p).there() { 0 } else { model(p).size },
        Part::Voice => halos_voice::to_download(),
    }
}

/// Downloads what is missing of it. Only ever called because somebody said so.
pub fn install(p: Part, work: &Work) -> Result<(), String> {
    match p {
        Part::Light | Part::LightDetailed => halos_normals::install(quality(p), &|v| work.at(v)),
        Part::Rotoscope => halos_roto::install(&|v| work.at(v)),
        Part::Words | Part::WordsBest => if model(p).there() { Ok(()) } else { model(p).download(work) },
        Part::Voice => halos_voice::install(&|v| work.at(v)),
    }
}

/// Downloads that go on in this program, or failed: for the app, and for AI tools.
static GETTING: Mutex<Vec<(Part, State)>> = Mutex::new(Vec::new());
static ENDED: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub enum State {
    /// Being downloaded; this says how far it is, and stops it.
    Going(Work),
    Failed(String),
}

fn all_states() -> MutexGuard<'static, Vec<(Part, State)>> {
    GETTING.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn state(p: Part) -> Option<State> {
    all_states().iter().find(|s| s.0 == p).map(|s| s.1.clone())
}

/// How many downloads have ended: when it changes, what is on the disk did too.
pub fn ended() -> u64 {
    ENDED.load(Ordering::Acquire)
}

/// One download, from when somebody asked for it until it is there, failed or was stopped.
pub struct Getting {
    part: Part,
    work: Work,
    failed: Option<String>,
}

impl Getting {
    /// An error if it is being downloaded already.
    pub fn begin(part: Part, work: &Work) -> Result<Getting, String> {
        let mut all = all_states();
        if let Some((_, State::Going(w))) = all.iter().find(|s| s.0 == part) {
            return Err(format!("{} is being downloaded already: {:.0}% is there", part.name(), w.progress.get() * 100.0));
        }
        all.retain(|s| s.0 != part);
        all.push((part, State::Going(work.clone())));
        Ok(Getting { part, work: work.clone(), failed: Some("It stopped unexpectedly".into()) })
    }

    pub fn run(mut self) -> Result<(), String> {
        let r = install(self.part, &self.work);
        // Stopped by hand is no failure.
        self.failed = r.as_ref().err().filter(|e| *e != "Stopped").cloned();
        r
    }
}

impl Drop for Getting {
    fn drop(&mut self) {
        let mut all = all_states();
        all.retain(|s| s.0 != self.part);
        all.extend(self.failed.take().map(|e| (self.part, State::Failed(e))));
        ENDED.fetch_add(1, Ordering::Release);
    }
}

/// Why it can't run on this computer.
pub fn needs(p: Part) -> Option<String> {
    match p {
        Part::Light | Part::LightDetailed => match light::availability(quality(p)) {
            Availability::NeedsGpu(n) => Some(n),
            _ => None,
        },
        _ => None,
    }
}

fn used_by(p: Part) -> &'static str {
    match p {
        Part::Light => "make_light_map quality:high",
        Part::LightDetailed => "make_light_map quality:detailed",
        Part::Rotoscope => "rotoscope",
        Part::Words | Part::WordsBest => "sound_text action:hear",
        Part::Voice => "sound_change_voice",
    }
}

fn about(p: Part) -> Value {
    let left = to_download(p);
    let mut v = json!({ "part": p.id(), "name": p.name(), "does": p.about(), "used_by": used_by(p), "ready": left == 0 && needs(p).is_none() });
    if left > 0 {
        v["download_mb"] = json!(left.div_ceil(1_000_000));
    }
    if let Some(n) = needs(p) {
        v["needs"] = json!(n);
    }
    match state(p) {
        Some(State::Going(w)) => v["downloading_percent"] = json!((w.progress.get() * 100.0).round()),
        Some(State::Failed(e)) => v["download_failed"] = json!(e),
        None => {}
    }
    v
}

pub fn begin(args: &Value) -> Result<Answer, String> {
    let part = match get(args, "part").and_then(Value::as_str) {
        None => None,
        Some(t) => Some(Part::named(t).ok_or_else(|| format!("no part {t}: {}", Part::ALL.map(Part::id).join(", ")))?),
    };
    if get(args, "download").and_then(Value::as_bool) != Some(true) {
        let list: Vec<Value> = Part::ALL.into_iter().filter(|p| part.is_none_or(|q| q == *p)).map(about).collect();
        return Ok(Answer::Now(json!({ "awake": halos_encore::active().map(Part::id), "parts": list })));
    }
    let p = part.ok_or("say which `part` to download")?;
    if let Some(n) = needs(p) {
        return Err(n);
    }
    Ok(Answer::Later(Slow {
        run: Box::new(move |w: &Work| {
            Getting::begin(p, w)?.run()?;
            Ok(Box::new(move |_: &mut dyn Host| Ok(about(p))))
        }),
    }))
}

pub fn call(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    match begin(args)? {
        Answer::Now(v) => Ok(v),
        Answer::Later(s) => (s.run)(&Work::default())?(h),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Session, tools};

    #[test]
    fn an_agent_sees_every_model_and_downloads_nothing_by_looking() {
        let mut h = Session::default();
        let v = tools::call(&mut h, NAME, &json!({})).unwrap();
        let parts = v["parts"].as_array().unwrap();
        assert_eq!(parts.len(), Part::ALL.len());
        let all = tools::list();
        for p in parts {
            // The tool it names is there.
            let by = p["used_by"].as_str().unwrap().split(' ').next().unwrap();
            assert!(all.iter().any(|t| t.name == by), "{by}");
            assert!(p["ready"] == true || p["download_mb"].as_u64().is_some_and(|m| m > 10) || p["needs"].is_string(), "{p}");
        }
        let v = tools::call(&mut h, NAME, &json!({ "part": "voice_changer" })).unwrap();
        assert_eq!((v["parts"].as_array().unwrap().len(), v["parts"][0]["name"].as_str()), (1, Some("Advance Voice Changer")));
        // What the user started in the app shows here too, and isn't started twice.
        let w = Work::default();
        w.progress.set(0.42);
        let g = Getting::begin(Part::Rotoscope, &w).unwrap();
        let of = |h: &mut Session| tools::call(h, NAME, &json!({ "part": "rotoscope" })).unwrap()["parts"][0].clone();
        assert_eq!(of(&mut h)["downloading_percent"], 42.0);
        assert!(tools::call(&mut h, NAME, &json!({ "part": "rotoscope", "download": true })).unwrap_err().contains("already: 42%"));
        let n = ended();
        drop(g);
        assert!(ended() > n && of(&mut h)["download_failed"].is_string() && of(&mut h)["downloading_percent"].is_null());
        assert!(tools::call(&mut h, NAME, &json!({ "part": "toaster" })).unwrap_err().contains("voice_changer"));
        assert!(tools::call(&mut h, NAME, &json!({ "download": true })).unwrap_err().contains("which"));
    }
}
