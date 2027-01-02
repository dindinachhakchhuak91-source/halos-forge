//! The AI tools of the sound edit (the Audio Edit workspace). They do what the page does,
//! through the same functions of `halos-core` and `halos-audio`, and every change is a
//! step the user can undo.
//!
//! What takes a while (writing down words, splitting, saving...) comes back as [`Slow`]:
//! the open app works on it beside the picture, `halos-mcp` just does it.

use std::path::{Path, PathBuf};

use halos_audio::deeds::{self, Deed};
use halos_audio::derive::Media;
use halos_audio::filters::{S, db};
use halos_audio::measure::{self, Work};
use halos_audio::{pcm, plugins, save, spectrum, speech, split, synth};
use halos_core::sound::*;
use halos_core::sound_fx::*;
use halos_core::{Id, MediaKind, SoundShelf, sound_text};
use serde_json::{Map, Value, json};

use crate::Host;
use crate::tools::{ToolDef, b, get, n, need_str, s, tool};

/// What is left to do with the edit once the work is done.
pub type After = Box<dyn FnOnce(&mut dyn Host) -> Result<Value, String> + Send>;

/// Work that takes a while and needs nothing of the app.
pub struct Slow {
    pub run: Box<dyn FnOnce(&Work) -> Result<After, String> + Send>,
}

pub enum Answer {
    Now(Value),
    Later(Slow),
}

pub fn is(name: &str) -> bool {
    name.starts_with("sound_") || name == "get_sound_edit"
}

/// Tools that change nothing.
pub fn only_reads(name: &str) -> bool {
    matches!(name, "get_sound_edit" | "sound_measure" | "sound_look" | "sound_library")
}

const SECS: &str = "seconds (12.5, \"1.5s\" or \"1:02.5\")";

fn sec(desc: &str) -> Value {
    json!({ "description": format!("{desc}, in {SECS}") })
}

fn list_of(what: Value, desc: &str) -> Value {
    json!({ "type": "array", "items": what, "description": desc })
}

fn map_of(desc: &str) -> Value {
    json!({ "type": "object", "description": desc })
}

fn names<const N: usize>(of: [&str; N]) -> String {
    of.join(", ")
}

/// Descriptions put together from the lists themselves can't go out of date.
fn told(text: String) -> &'static str {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static ALL: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let mut all = ALL.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = all.get(&text) {
        return t;
    }
    let t: &'static str = Box::leak(text.clone().into_boxed_str());
    all.insert(text, t);
    t
}

pub fn list() -> Vec<ToolDef> {
    let track = s("Track name, id or place from the top, e.g. \"Host\" or \"1\"");
    let sound = s("Sound name (if only one has it) or id");
    let sounds = list_of(json!({ "type": "string" }), "Sounds by name or id. Or give `track` for all on it");
    let voices = NOISES.map(|x| x.0).join(", ");
    let qualities = QUALITIES.map(|q| format!("{} ({})", q.0, q.1.to_lowercase())).join(", ");
    let styles = names(STYLES.map(|q| q.0));
    let targets = TARGETS.map(|t| format!("{} ({} LUFS)", t.0, t.1)).join(", ");
    vec![
        tool("get_sound_edit", "The sound edit (Audio Edit workspace): a multitrack audio editor of its own, apart from the video timeline. Lists tracks with their sounds, voice settings, effects, volume lines; shared effects, master, markers, tempo, key and the undo steps. All times here are SECONDS, not frames. Call this before the other sound_ tools. Start one with sound_add. E.g. {} or {\"track\":\"Host\"}.", json!({ "track": track }), &[]),
        tool("sound_add", "Adds sound to the sound edit. Give one of: `files` (paths: audio, or video with sound), `media` (from the project's media), `library` (a built-in sound by name, see sound_library), `describe` (a sound in words: \"long deep whoosh, far away\", \"rain for 20 seconds\", \"tone 440 hz 3 seconds\"), `speak` (text to voice), or `from_video` (all sound of the video edit, one track per audio track). Without `track` it goes on a new or fitting track. Returns the new tracks and sounds. E.g. {\"files\":[\"C:/talk.wav\"]}, {\"describe\":\"soft rain for 30 seconds\",\"at\":0}, {\"speak\":\"Welcome back.\",\"voice\":\"Zira\",\"mood\":\"Happy\",\"at\":2}.", json!({ "files": list_of(json!({ "type": "string" }), "Paths of files on this computer"), "media": s("Media name or id in the project"), "library": s("Name of a built-in sound"), "describe": s("The sound in words"), "speak": s("Text to say"), "voice": s("Who says it: a speaker from sound_library, or \"mine\" for a voice like the one on the voice tracks"), "mood": s("Neutral, Happy, Serious, Excited or Whisper"), "speed": n("Percent, 50-200, default 100"), "from_video": b("Bring in the video edit's sound"), "at": sec("Where it starts; default 0, or after the last sound on `track`"), "track": track }), &[]),
        tool("sound_edit", "Cuts and moves sounds. `action`: cut (at `at`, on `sounds`, a track, or all), delete, move (`by` seconds, never before 0, and/or `down` tracks), copy (a copy at `at`), join (two that touch become one; others are made one new file). Or a part of time `from`..`to` on `tracks` (none = all): delete_part, keep_part (only it stays), silence_part, copy_part (to `at`). `close`: what follows moves up into the gap (default true for delete_part, false for delete). E.g. {\"action\":\"delete_part\",\"from\":12.5,\"to\":14}, {\"action\":\"move\",\"sounds\":[\"Intro\"],\"by\":-1.5}.", json!({ "action": s("cut, delete, move, copy, join, delete_part, keep_part, silence_part or copy_part"), "sound": sound, "sounds": sounds, "track": track, "tracks": list_of(json!({ "type": "string" }), "Tracks of a part; none = all"), "at": sec("Where"), "by": n("Seconds later (or earlier, negative)"), "down": n("Tracks down (or up, negative)"), "from": sec("Start of the part"), "to": sec("End of the part"), "close": b("Close the gap") }), &["action"]),
        tool("sound_set", told(format!("Changes how sounds play. Volume in dB, pitch in semitones (speed stays), speed in percent (pitch stays, unless keep is Tape), fades in seconds. `shape` of the fades: {}. `keep` says what it is so stretching stays clean: Voice, Music, Drums, Tape. `sides`: {} (for recordings with one good side). E.g. {{\"sounds\":[\"Morning Light\"],\"volume_db\":-6,\"fade_in\":2,\"fade_out\":5}}.", names(SHAPES), names(SIDES))), json!({ "sound": sound, "sounds": sounds, "track": track, "name": s("New name"), "start": sec("Move its start to"), "trim_start": sec("Cut off everything before"), "trim_end": sec("Cut off everything after (or let it play on to)"), "volume_db": n("-60 to 36"), "pitch": n("Semitones, -24 to 24"), "speed": n("Percent, 5 to 2000"), "fade_in": n("Seconds"), "fade_out": n("Seconds"), "shape": s("How fades bend"), "keep": s("Voice, Music, Drums or Tape"), "sides": s("Which side of the file"), "reverse": b("Backwards"), "mute": b("Silent"), "repeat": b("Start again when its file ends (then trim_end longer)"), "lock": b("Can't be changed"), "file": s("Another file in its place") }), &[]),
        tool("sound_track", told(format!("Adds, changes, moves or removes tracks. `action`: set (default), add, remove, duplicate, move (`to`, 1 = top), group (a new group track at this place; put others in with into). `kind`: Voice, Music, Ambience, Effects; voice tracks have the easy voice controls (sound_voice). `sends`: percent to each shared effect, e.g. {{\"Reverb\":20}}. `quick`: the quick fixes and how much, percent or false: {}. E.g. {{\"track\":\"Music\",\"volume_db\":-8,\"quick\":{{\"Duck\":60}}}}, {{\"action\":\"add\",\"name\":\"Guest\",\"kind\":\"Voice\"}}.", FIXES.map(|f| format!("{} ({})", f.0, f.1.to_lowercase())).join(", "))), json!({ "action": s("set, add, remove, duplicate, move or group"), "track": track, "name": s("Name"), "kind": s("Voice, Music, Ambience or Effects"), "color": json!({ "type": "array", "items": { "type": "integer" }, "description": "[r,g,b]" }), "volume_db": n("Fader, -60 to 12"), "pan": n("-100 left to 100 right"), "mute": b("Silent"), "solo": b("Only this one plays"), "lock": b("Can't be changed"), "freeze": b("Work its effects out once, to save power"), "mono": b("Both sides the same"), "flip": b("Upside down (against cancelling)"), "delay_ms": n("Later, or earlier if negative, -500 to 500"), "sends": map_of("Shared effect: percent"), "quick": map_of("Quick fix: percent, true or false"), "into": s("Group it goes into, or \"\" for none"), "to": n("New place, 1 = top") }), &[]),
        tool("sound_voice", told(format!("The easy way to make a voice sound good: less noise, better quality, another sound. `fix:true` does all of it at once (strong noise removal, studio quality) and is the best start. Then change single things: `noise` (Off, Light, Strong, Voice Only, or 0-100), `remove` (which noises: {voices}), `quality` ({qualities}), or its parts clarity, warmth, closeness, evenness (0-100); `sounds_like` ({styles}) with `amount` 0-100, `pitch` and `body` in semitones. `after:false` plays it as recorded, to compare. `learn_noise`: true (finds a quiet part) or {{\"from\":1,\"to\":2}} where only noise is heard. `like`: a sound or media with another voice to come near to. `save_as` / `use` keep and use settings by name in every project. `everyone:true` does it on every voice track. E.g. {{\"track\":\"Host\",\"fix\":true}}, {{\"track\":\"Host\",\"sounds_like\":\"Narrator\"}}.")), json!({ "track": track, "everyone": b("Every voice track"), "fix": b("The one-button fix"), "reset": b("Back to as recorded"), "noise": json!({ "description": "Off, Light, Strong, Voice Only, or 0-100" }), "remove": list_of(json!({ "type": "string" }), "Which noises go; the others stay"), "quality": s("As Is, Clear, Studio or Radio"), "clarity": n("0-100"), "warmth": n("0-100"), "closeness": n("0-100"), "evenness": n("0-100"), "sounds_like": s("Another sound of the voice"), "amount": n("How much of it, 0-100"), "pitch": n("Semitones, -12 to 12"), "body": n("Size of the speaker in semitones, -12 to 12"), "after": b("Hear it with the changes"), "learn_noise": json!({ "description": "true, or {from,to}" }), "like": s("Sound or media to sound like"), "save_as": s("Keep these settings under a name"), "use": s("Use kept settings") }), &[]),
        tool("sound_change_voice", told(format!("Advance Voice Changer: another person says it, speech to speech. Words, timing, loudness and emotion stay as they were acted (shouts, whispers, laughs, pauses); only who speaks changes. For recordings of one speaker each; take music and noise away first (sound_do split, sound_voice fix). `voice`: {people}. Every recording on a track counts as one person and moves to the pitch of the new voice; `pitch` goes up or down from there in semitones (-12 to 12). `keep_pitch:true` for singing: stays in its key and melody (then move whole octaves with pitch:12 or -12 if it is far from the voice). Without `sounds` or `track` it takes the only voice track. Every sound gets the voice as a new take (\"As Maya\") and plays it; the recording stays: sound_takes use, take 1 goes back. Another voice is always made from the recording. Give different tracks different voices to play several characters alone. The voices are mixtures and no real person. Takes about 10 seconds per minute of speech with a graphics card of 2 GB, and about as long as the speech without one. The first time its AI model (a part of Halos Encore) has to be downloaded: the reply says how big it is; ask the user, and call again with download:true only if they agree. E.g. {{\"track\":\"Host\",\"voice\":\"Maya\"}}, {{\"sounds\":[\"Line 3\"],\"voice\":\"Atlas\",\"pitch\":-2}}.", people = halos_voice::voices::VOICES.iter().map(|v| format!("{} ({})", v.name, v.about.to_lowercase())).collect::<Vec<_>>().join(", "))), json!({ "sound": sound, "sounds": sounds, "track": track, "voice": s("Who says it"), "pitch": n("Semitones, -12 to 12, default 0"), "keep_pitch": b("Keep the melody and key, for singing"), "download": b("The user agreed to download the AI model") }), &["voice"]),
        tool("sound_effect", "Effects on a track, on a shared effect (\"bus:Reverb\") or on the whole mix (\"master\"). `action`: add (default; `effect` is a name from sound_library what:effects), set (change one that is there), remove, move (`to`, 1 = first). `params` by control name, e.g. {\"Threshold\":-24,\"Ratio\":3}; or a `preset`. `like`: the recording that Match Tone, Match Room and Real Room follow. Plug-ins (VST3, CLAP) are added by their own name. E.g. {\"on\":\"Host\",\"effect\":\"Compressor\",\"preset\":\"Podcast\"}, {\"on\":\"master\",\"action\":\"set\",\"effect\":\"Limiter\",\"params\":{\"Ceiling\":-1}}.", json!({ "on": s("Track name, \"bus:NAME\" or \"master\""), "action": s("add, set, remove or move"), "effect": s("Its name (or its number on the list, 1 = first)"), "params": map_of("Control: value"), "preset": s("Ready-made settings"), "enabled": b("On or off"), "like": s("Sound, media or file it follows"), "to": n("New place, 1 = first") }), &["on", "effect"]),
        tool("sound_line", "Changes something over time (automation): a line of points over a track, straight between them. `what`: volume (dB on top of the fader), pan (-100..100), mute (1 = silent), clarity (percent of the voice's), \"send:Reverb\" (percent), or \"Compressor:Threshold\" (a control of an effect on the track). `points` [[seconds, value], ...] take the place of the points between the first and the last; `clear:true` takes the line away. E.g. {\"track\":\"Music\",\"what\":\"volume\",\"points\":[[10,0],[11,-12],[20,-12],[21,0]]}.", json!({ "track": track, "what": s("What changes"), "points": list_of(json!({ "type": "array", "items": { "type": "number" } }), "[[seconds, value], ...]"), "clear": b("Take the line away") }), &["track", "what"]),
        tool("sound_mix", told(format!("Settings of the whole edit. `target`: what it is made for: {targets}. `tempo` in beats per minute, `key` like \"A Minor\" (scales: {}), `crossfade` (sounds that overlap blend), `mix` A, B or C (keep up to three mixes and compare), `master_db`. `bus`: a shared effect to change or add: {{\"name\":\"Echo\",\"volume_db\":-9,\"mute\":false}}, {{\"add\":\"Reverb\",\"name\":\"Big Hall\"}}, {{\"name\":\"Echo\",\"remove\":true}}. E.g. {{\"target\":\"Podcast\",\"tempo\":120}}.", names(SCALES.map(|x| x.0)))), json!({ "target": s("What it is made for"), "tempo": n("20-300"), "key": s("e.g. \"C# Major\""), "crossfade": b("Overlaps blend"), "mix": s("A, B or C"), "master_db": n("-60 to 12"), "bus": map_of("A shared effect") }), &[]),
        tool("sound_do", "Listens to sounds and does a job on them. `job`: match_loudness (the whole mix to its target), finish (sets tone, compressor and limiter of the whole mix by listening), duck (music goes quiet under voices), normalize (`to_db`, default -1), remove_silence (`below_db`, `longer` and `keep` in seconds; without below_db it is found out), cut_pauses (cuts at every pause), line_up (recordings of the same moment on several tracks, to the first), split (`way`: voice_and_music, instruments, speakers, film; new tracks; a voice taken out of music isn't perfectly clean), make_one (takes or neighbors become one new file), chapters (at long pauses), find_tempo, to_beat (bends a sound onto the beats), find_key, keep (into My Sounds, for every project). Returns what was found or changed. E.g. {\"job\":\"remove_silence\",\"track\":\"Host\",\"longer\":0.8,\"keep\":0.3}, {\"job\":\"split\",\"sound\":\"Song\",\"way\":\"instruments\"}.", json!({ "job": s("What to do"), "sound": sound, "sounds": sounds, "track": track, "to_db": n("Highest peak for normalize"), "below_db": n("Quieter than this is silence"), "longer": n("Only silences longer than this, seconds; default 0.6"), "keep": n("Seconds of silence that stay before and after each sound; default 0.2"), "way": s("voice_and_music, instruments, speakers or film"), "people": n("How many speakers; 0 = found out") }), &["job"]),
        tool("sound_text", "Edit speech as text. First action:\"hear\" writes down the words of the voice tracks (or `sounds`); then action:\"read\" gives lines with word ids like \"0:12\" (list:word), who speaks and when; words already cut are in `cut`. action:\"cut\" takes words out of the sound (and closes the gap), \"restore\" brings them back; pick them with `words` (ids or ranges \"0:12-0:19\"), `find` (a phrase) or `kind` (um, pause, again = said twice). \"say_instead\": says `text` in place of one word, in the same voice. \"correct\": only fixes the written word. \"speaker\": who says `words` (`who`, a name). \"rename\": `who` to `name`. \"captions\": puts them on the video edit. \"export\": to `path` (.txt, .srt, .vtt). \"say_again\": every line in `lines` [{from,to,text}] is spoken by `voice` on a new track, in time with the original (translate the text yourself to dub). E.g. {\"action\":\"cut\",\"kind\":\"um\"}, {\"action\":\"cut\",\"find\":\"you know what\"}.", json!({ "action": s("hear, read, cut, restore, say_instead, correct, speaker, rename, captions, export or say_again"), "sound": sound, "sounds": sounds, "track": track, "language": s("Two letters, e.g. \"en\"; empty = found out (needs the Whisper Small model)"), "words": list_of(json!({ "type": "string" }), "Word ids or ranges"), "find": s("A phrase as it is written"), "kind": s("um, pause or again"), "text": s("New word(s)"), "who": s("Speaker name"), "name": s("New name"), "path": s("File to write"), "lines": list_of(json!({ "type": "object" }), "[{from,to,text}]"), "voice": s("Speaker from sound_library"), "from": sec("Only words from here"), "to": sec("Only words up to here") }), &["action"]),
        tool("sound_takes", "Several recordings of the same part on top of each other: hear the best of each. action:\"add\" gives `sound` another take (`file` or `media`, read from `offset` seconds of it; or `other`, a sound that then moves in), \"use\" hears `take` (1 = first) through all of it, or only `from`..`to` seconds, \"best\" picks the clearest take for every part, \"remove\" forgets `take`, \"blend\" sets whether takes crossfade (`on`). sound_do make_one turns it into one file. E.g. {\"action\":\"use\",\"sound\":\"Intro\",\"take\":2,\"from\":4,\"to\":6.5}.", json!({ "action": s("add, use, best, remove or blend"), "sound": sound, "file": s("Path"), "media": s("Media name or id"), "other": s("Another sound"), "offset": n("Seconds into the file"), "name": s("Name of the take"), "take": n("1 = first"), "from": sec("Start of the part"), "to": sec("End of the part"), "on": b("Crossfade between takes") }), &["action", "sound"]),
        tool("sound_notes", "Tunes singing or an instrument (one voice at a time). action:\"find\" finds its notes, \"read\" lists them (`pitch` as sung, `to` where it is moved; 60 = middle C, 69 = A 440 Hz; times in the edit), \"tune\" pulls all to the key of the edit by `strength` percent (sound_mix key, or sound_do find_key first), \"set\" moves single notes: `notes` [{\"note\":3,\"to\":62}] (or \"by\":-1), `steady` 0-100 holds them more even, \"clear\" puts it back. E.g. {\"action\":\"tune\",\"sound\":\"Vocals\",\"strength\":80}.", json!({ "action": s("find, read, tune, set or clear"), "sound": sound, "strength": n("Percent, default 100"), "notes": list_of(json!({ "type": "object" }), "[{note, to} or {note, by}]"), "steady": n("0-100") }), &["action", "sound"]),
        tool("sound_repair", "Repairs one spot by time and pitch, like retouching a photo: a cough, a phone ringing, a chair. See it first with sound_look. `areas`: [{\"from\":3.2,\"to\":3.6,\"low\":900,\"high\":1400}] (seconds of the edit, Hz). `how`: heal (filled from around it, default), quieter (by `db`), take_out (moved to a track of its own). `alike:true` finds every other noise like the first area in the sound. `undo:true` takes all such repairs off the sound. E.g. {\"sound\":\"Interview\",\"areas\":[{\"from\":12.1,\"to\":12.4,\"low\":2000,\"high\":6000}]}.", json!({ "sound": sound, "areas": list_of(json!({ "type": "object" }), "[{from,to,low,high}]"), "how": s("heal, quieter or take_out"), "db": n("For quieter, default -12"), "alike": b("Also every one like it"), "undo": b("Take the repairs off") }), &["sound"]),
        tool("sound_mark", "Markers, chapters and regions of the sound edit. action:\"add\" (`kind`: marker, chapter, region; `at`, `name`, `len` seconds for a region), \"remove\" or \"set\" (`mark`: name or number, 1 = first), \"clear\", \"read_file\" (a list like \"0:00 Intro\", also other editors' labels) and \"write_file\" with `path`. Chapters are saved into MP3/M4A files. sound_do chapters finds them by itself. E.g. {\"action\":\"add\",\"kind\":\"chapter\",\"at\":0,\"name\":\"Hello\"}.", json!({ "action": s("add, set, remove, clear, read_file or write_file"), "kind": s("marker, chapter or region"), "mark": s("Name or number"), "at": sec("Where"), "len": n("Seconds, for a region"), "name": s("Name"), "path": s("File") }), &["action"]),
        tool("sound_measure", "Listens to the finished mix for you: loudness (LUFS), loudest part, highest peak (dBTP), noise, range, whether left and right cancel, against the target; `levels` (loudness of 3 s around every `step` seconds, -70 = silent); and `problems` in the recordings (hum, noise, clicks, pops, breaths, distortion, one side...) with where they are. `fix`: true repairs all of them, or a list of problem names. Changes nothing without fix. E.g. {}, {\"from\":10,\"to\":20}, {\"fix\":[\"Hum\",\"Clicks\"]}.", json!({ "from": sec("Only from here"), "to": sec("Only up to here"), "step": n("Seconds between levels, default 1 (at least 1)"), "problems": b("Look for problems, default true"), "fix": json!({ "description": "true or a list of problem names" }) }), &[]),
        tool("sound_look", "A picture of a sound, or of the finished mix without `sound`: pitch going up (40 Hz to 20 kHz, each 10x equally far), time to the right, louder is brighter. See hum (level lines at the bottom), clicks (upright lines), hiss, silence, or where a noise is, for sound_repair. Returns the image with its times and the pitch at each tenth of its height. E.g. {\"sound\":\"Interview\",\"from\":10,\"to\":15}.", json!({ "sound": sound, "from": sec("From"), "to": sec("To; at most 10 minutes"), "width": n("Pixels, 200-1600, default 1000"), "height": n("Pixels, 100-800, default 400") }), &[]),
        tool("sound_save", told(format!("Saves the finished sound. `path` ends in the format: .wav, .flac, .mp3, .m4a, .ogg, .opus. `what`: mix (default), tracks (one file each), chapters (one file each). `track` saves only that one. `loudness`: LUFS (-14), a target ({}), or true for the edit's own; the peak stays under -1 dB. `to_video:true` puts the finished sound on the video edit's own \"Audio Edit\" audio track and turns off the tracks it came from (no path needed). E.g. {{\"path\":\"C:/Episode 1.mp3\",\"loudness\":\"Podcast\",\"title\":\"Episode 1\"}}.", names(TARGETS.map(|t| t.0)))), json!({ "path": s("File to write"), "what": s("mix, tracks or chapters"), "track": track, "from": sec("Only from here"), "to": sec("Only up to here"), "loudness": json!({ "description": "LUFS, a target's name, or true" }), "rate": n("44100, 48000 (default), 96000 or 192000"), "bits": n("16, 24 (default) or 32, for wav and flac"), "kbps": n("96, 128, 192 (default), 256 or 320"), "title": s("Title"), "artist": s("Artist"), "album": s("Album"), "cover": s("Picture file"), "chapters": b("Write chapters into the file, default true"), "overwrite": b("Replace a file that is there"), "to_video": b("Onto the video edit") }), &[]),
        tool("sound_batch", told(format!("Does the same to many files at once, without the sound edit; the originals stay. `steps`, in order: {}. Results go to the folder `out`. E.g. {{\"files\":[\"C:/a.wav\",\"C:/b.mp3\"],\"steps\":[\"Remove Noise\",\"Match Loudness\"],\"target\":\"Podcast\",\"out\":\"C:/Clean\"}}.", names(deeds::STEPS))), json!({ "files": list_of(json!({ "type": "string" }), "Paths"), "steps": list_of(json!({ "type": "string" }), "What to do"), "out": s("Folder for the results"), "target": s("For Match Loudness; default the edit's"), "format": s("For Another Format: wav, flac, mp3, m4a, ogg or opus"), "kbps": n("96-320") }), &["files", "steps", "out"]),
        tool("sound_library", "What there is to use. `what`: sounds (built-in music, effects, ambience, tones for sound_add library), effects (every effect with its controls, ranges and presets for sound_effect), speakers (voices for speak), voices (voice settings kept by the user), mine (the user's own sounds), plugins (VST3 and CLAP found; `look:true` looks again, `folder` adds a place to look). `search` filters by word. E.g. {\"what\":\"effects\",\"search\":\"reverb\"}.", json!({ "what": s("sounds, effects, speakers, voices, mine or plugins"), "search": s("Only what has this word"), "look": b("Look for plug-ins again"), "folder": s("Another folder with plug-ins") }), &["what"]),
        tool("sound_undo", "Undoes the last step of the sound edit (its own history, apart from `undo` of the video edit and the animation), or `redo:true`, or goes to step number `to` of get_sound_edit's steps. E.g. {}.", json!({ "redo": b("The other way"), "to": n("Step number") }), &[]),
        tool("sound_play", "Shows the sound edit to the user in the open app: goes to the Audio Edit workspace, picks `track` or `sound`, moves the playhead to `at`, and with `play` true plays aloud from there (false stops). Only when the Halos app is open. E.g. {\"track\":\"Host\",\"at\":5,\"play\":true}.", json!({ "track": track, "sound": sound, "at": sec("Playhead"), "play": b("Play or stop") }), &[]),
    ]
}

// ---------------------------------------------------------------------------------
// Reading what was asked

/// The arguments with a number written as text where text is asked for. Any other wrong
/// kind of value is said, never passed over.
fn typed(schema: &Value, args: &Value) -> Result<Value, String> {
    let mut args = args.clone();
    let as_text = |v: &mut Value| if v.is_number() { *v = json!(v.to_string()) };
    for (k, v) in args.as_object_mut().into_iter().flatten().filter(|(_, v)| !v.is_null()) {
        let want = &schema[k.as_str()];
        let fine = match want["type"].as_str() {
            Some("string") => {
                as_text(v);
                v.is_string()
            }
            Some("array") => {
                if want["items"]["type"] == "string"
                    && let Some(l) = v.as_array_mut()
                {
                    l.iter_mut().for_each(as_text);
                }
                // One thing is a list of one.
                v.is_array() || v.is_string()
            }
            Some("object") => v.is_object(),
            Some("number" | "integer") => v.is_number(),
            Some("boolean") => v.is_boolean(),
            _ => true,
        };
        if !fine {
            return Err(format!("`{k}` must be {}: {}", match want["type"].as_str() { Some("string") => "text", Some("array") => "a list", Some("object") => "an object {..}", Some("boolean") => "true or false", _ => "a number" }, want["description"].as_str().unwrap_or("")));
        }
    }
    Ok(args)
}

fn doc(h: &dyn Host) -> &SoundEdit {
    &h.project().sound
}

/// The media files of the project.
fn files(h: &dyn Host) -> Media {
    h.project().media.iter().map(|m| (m.id, m.path.clone())).collect()
}

fn text<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    get(args, key).and_then(Value::as_str)
}

fn on(args: &Value, key: &str) -> Result<Option<bool>, String> {
    get(args, key).map(|v| v.as_bool().ok_or_else(|| format!("`{key}` must be true or false"))).transpose()
}

fn num(args: &Value, key: &str, lo: f64, hi: f64) -> Result<Option<f64>, String> {
    let Some(v) = get(args, key) else { return Ok(None) };
    let v = v.as_f64().ok_or_else(|| format!("`{key}` must be a number"))?;
    if !(lo..=hi).contains(&v) {
        return Err(format!("`{key}` goes from {lo} to {hi}"));
    }
    Ok(Some(v))
}

/// 12.5, "12.5s", "1:02.5" or "1:00:02.5".
fn seconds(v: &Value) -> Option<f64> {
    if let Some(x) = v.as_f64().or_else(|| v.get("seconds")?.as_f64()) {
        return (x >= 0.0).then_some(x);
    }
    let t = v.as_str()?.trim().trim_end_matches('s').trim();
    let mut out = 0.0;
    for p in t.split(':') {
        out = out * 60.0 + p.trim().parse::<f64>().ok().filter(|x| *x >= 0.0)?;
    }
    Some(out)
}

fn secs(args: &Value, key: &str) -> Result<Option<f64>, String> {
    get(args, key).map(|v| seconds(v).ok_or_else(|| format!("`{key}` must be {SECS}"))).transpose()
}

fn need_secs(args: &Value, key: &str) -> Result<f64, String> {
    secs(args, key)?.ok_or_else(|| format!("missing `{key}` (in seconds)"))
}

/// `from`..`to`, if given.
fn part(args: &Value) -> Result<Option<(f64, f64)>, String> {
    match (secs(args, "from")?, secs(args, "to")?) {
        (None, None) => Ok(None),
        (a, Some(b)) if b > a.unwrap_or(0.0) + 1e-3 => Ok(Some((a.unwrap_or(0.0), b))),
        (Some(a), None) => Ok(Some((a, f64::MAX))),
        _ => Err("`to` must be later than `from`".into()),
    }
}

fn strings(args: &Value, key: &str) -> Result<Vec<String>, String> {
    match get(args, key) {
        None => Ok(Vec::new()),
        Some(Value::String(s)) => Ok(vec![s.clone()]),
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| format!("`{key}` must be a list of strings")),
    }
}

/// Its place in a list of names, however it is written.
fn one_of<'a>(what: &str, name: &str, all: impl IntoIterator<Item = &'a str>) -> Result<usize, String> {
    let key = |s: &str| s.chars().filter(|c| c.is_alphanumeric() || *c == '#').collect::<String>().to_lowercase();
    let all: Vec<&str> = all.into_iter().collect();
    all.iter().position(|a| key(a) == key(name)).ok_or_else(|| format!("no {what} \"{name}\": {}", all.join(", ")))
}

fn track_named(d: &SoundEdit, name: &str) -> Result<usize, String> {
    if let Some(i) = d.tracks.iter().position(|t| t.id.0.to_string() == name) {
        return Ok(i);
    }
    let hits: Vec<usize> = (0..d.tracks.len()).filter(|i| d.tracks[*i].name.eq_ignore_ascii_case(name.trim())).collect();
    match hits[..] {
        [i] => Ok(i),
        [] if d.tracks.is_empty() => Err("the sound edit is empty: sound_add something first".into()),
        [] if name.trim().parse().is_ok_and(|n: usize| (1..=d.tracks.len()).contains(&n)) => Ok(name.trim().parse::<usize>().unwrap() - 1),
        [] => Err(format!("no track \"{name}\": {}", d.tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", "))),
        _ => Err(format!("several tracks are called \"{name}\": use the id")),
    }
}

fn track_arg(d: &SoundEdit, args: &Value) -> Result<usize, String> {
    match text(args, "track") {
        Some(t) => track_named(d, t),
        None if d.tracks.len() == 1 => Ok(0),
        None => Err(format!("missing `track`: {}", if d.tracks.is_empty() { "there are none yet, sound_add something first".into() } else { d.tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", ") })),
    }
}

fn sound_named(d: &SoundEdit, name: &str) -> Result<Id, String> {
    let all = || d.tracks.iter().flat_map(|t| &t.sounds);
    if let Some(s) = all().find(|s| s.id.0.to_string() == name) {
        return Ok(s.id);
    }
    let hits: Vec<&Sound> = all().filter(|s| s.name.eq_ignore_ascii_case(name.trim())).collect();
    match hits[..] {
        [s] => Ok(s.id),
        [] => {
            let mut have: Vec<&str> = all().map(|s| s.name.as_str()).collect();
            have.dedup();
            have.truncate(30);
            Err(format!("no sound \"{name}\"{}", if have.is_empty() { ": the sound edit is empty, sound_add something first".into() } else { format!(": {}", have.join(", ")) }))
        }
        _ => Err(format!("{} sounds are called \"{name}\": use an id: {}", hits.len(), hits.iter().take(8).map(|s| format!("{} (at {:.2} s)", s.id.0, s.start)).collect::<Vec<_>>().join(", "))),
    }
}

/// `sound`, `sounds`, or all of `track`.
fn sounds_arg(d: &SoundEdit, args: &Value) -> Result<Vec<Id>, String> {
    let mut names = strings(args, "sounds")?;
    names.extend(strings(args, "sound")?);
    if names.is_empty() {
        let Some(t) = text(args, "track") else { return Ok(Vec::new()) };
        return Ok(d.tracks[track_named(d, t)?].sounds.iter().map(|s| s.id).collect());
    }
    names.iter().map(|n| sound_named(d, n)).collect()
}

fn need_sounds(d: &SoundEdit, args: &Value) -> Result<Vec<Id>, String> {
    let v = sounds_arg(d, args)?;
    if v.is_empty() { Err("say which: `sounds` (names or ids) or `track`".into()) } else { Ok(v) }
}

/// Sounds that may be changed.
fn open_sounds(d: &SoundEdit, args: &Value) -> Result<Vec<Id>, String> {
    let v = need_sounds(d, args)?;
    for id in &v {
        let (t, k) = d.find(*id).ok_or("It isn't there any more")?;
        if d.tracks[t].locked || d.tracks[t].sounds[k].locked {
            return Err(format!("{} is locked: unlock it first with `lock`:false ({})", d.tracks[t].sounds[k].name, if d.tracks[t].locked { "sound_track" } else { "sound_set" }));
        }
    }
    Ok(v)
}

fn media_named(h: &dyn Host, name: &str) -> Result<Id, String> {
    let m = &h.project().media;
    if let Some(x) = m.iter().find(|m| m.id.0.to_string() == name || m.path == name) {
        return Ok(x.id);
    }
    m.iter().find(|m| m.name.eq_ignore_ascii_case(name.trim())).map(|m| m.id).ok_or_else(|| format!("no media \"{name}\" in the project"))
}

fn there(path: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(path);
    if p.is_file() { Ok(p) } else { Err(format!("no such file: {path}")) }
}

fn add_media(h: &mut dyn Host, path: &Path, name: &str) -> Id {
    let kind = if halos_media::probe(&path.to_string_lossy()).is_ok_and(|p| p.has_video && !p.is_still) { MediaKind::Video } else { MediaKind::Audio };
    let p = h.project_mut();
    let id = deeds::add_file(&mut p.media, path, name, kind, "");
    // Its length, if it was read already.
    if let Some(m) = p.media.iter_mut().find(|m| m.id == id)
        && !m.probed
        && let Ok(x) = pcm::store().media_now(&path.to_string_lossy())
    {
        m.duration_secs = Some(x.secs());
    }
    id
}

/// A sound's file, a media of the project, or a file on this computer.
fn recording(h: &mut dyn Host, name: &str) -> Result<Id, String> {
    if let Ok(id) = sound_named(doc(h), name) {
        return Ok(doc(h).sound(id).expect("found").media);
    }
    if let Ok(id) = media_named(h, name) {
        return Ok(id);
    }
    let p = there(name).map_err(|_| format!("no sound, media or file \"{name}\""))?;
    pcm::store().media_now(name)?;
    let file = p.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
    Ok(add_media(h, &p, &file))
}

// ---------------------------------------------------------------------------------
// Saying how it is

fn r3(v: f64) -> Value {
    json!((v * 1000.0).round() / 1000.0)
}

fn r2(v: f32) -> Value {
    json!((v as f64 * 100.0).round() / 100.0)
}

/// The controls of an effect by name, with their range and unit.
fn controls(e: &SoundEffect) -> Vec<(String, f32, f32, f32, &str)> {
    if let Some(p) = &e.plugin {
        return p.controls.iter().map(|c| (c.1.clone(), c.2, c.3, c.4, "")).collect();
    }
    own_controls(e.kind)
}

fn own_controls(kind: usize) -> Vec<(String, f32, f32, f32, &'static str)> {
    let mut last = "";
    EFFECTS[kind]
        .controls
        .iter()
        .map(|c| {
            // The equalizer's bands: where, and then how much.
            let name = if c.0.is_empty() { format!("{last} Gain") } else { c.0.to_string() };
            last = c.0;
            (name, c.1, c.2, c.3, c.4.trim())
        })
        .collect()
}

fn effect_json(h: &dyn Host, e: &SoundEffect) -> Value {
    let mut v = json!({ "effect": e.name(), "params": e.values.iter().zip(controls(e)).map(|(v, c)| (c.0, r2(*v))).collect::<Map<_, _>>() });
    if !e.on {
        v["enabled"] = json!(false);
    }
    if let Some(m) = e.like.and_then(|id| h.project().media(id)) {
        v["like"] = json!(m.name);
    }
    v
}

fn line_name(d: &SoundEdit, t: &SoundTrack, of: LineOf) -> String {
    match of {
        LineOf::Volume => "volume".into(),
        LineOf::Pan => "pan".into(),
        LineOf::Mute => "mute".into(),
        LineOf::Clarity => "clarity".into(),
        LineOf::Send(b) => format!("send:{}", d.buses.get(b).map_or("?", |b| &b.name)),
        LineOf::Effect(id, c) => t.effect(id).map_or("?".into(), |e| format!("{}:{}", e.name(), controls(e).get(c).map_or("?", |c| &c.0))),
    }
}

fn sound_json(h: &dyn Host, s: &Sound) -> Value {
    let mut v = json!({ "id": s.id, "name": s.name, "start": r3(s.start), "end": r3(s.end()), "file": h.project().media(s.media).map(|m| m.name.clone()), "file_from": r3(s.offset) });
    let mut put = |k: &str, x: Value, plain: bool| {
        if !plain {
            v[k] = x;
        }
    };
    put("volume_db", r2(s.volume), s.volume == 0.0);
    put("pitch", r2(s.pitch), s.pitch == 0.0);
    put("speed", r2(s.speed), s.speed == 100.0);
    put("fade_in", r2(s.fade_in), s.fade_in == 0.0);
    put("fade_out", r2(s.fade_out), s.fade_out == 0.0);
    put("shape", json!(SHAPES[s.shape.min(4)]), s.shape == 1 || s.fade_in + s.fade_out == 0.0);
    put("keep", json!(KEEPS[s.stretch.min(3)]), s.stretch == 0);
    put("sides", json!(SIDES[s.sides.min(3)]), s.sides == 0);
    put("reverse", json!(true), !s.reverse);
    put("muted", json!(true), !s.muted);
    put("repeat", json!(true), !s.repeat);
    put("locked", json!(true), !s.locked);
    put("notes", json!(s.notes.len()), s.notes.is_empty());
    put("repairs", json!(s.mends.len()), s.mends.is_empty());
    let mut from = 0.0;
    let heard: Vec<Value> = s.parts.iter().map(|(to, k)| { let a = from; from = *to; json!({ "from": r3(s.start + a as f64 * s.len), "to": r3(s.start + *to as f64 * s.len), "take": k + 1 }) }).collect();
    put("takes", json!({ "names": s.takes.iter().map(|t| &t.name).collect::<Vec<_>>(), "heard": heard }), s.takes.is_empty());
    v
}

fn voice_json(v: &Voice) -> Value {
    json!({
        "after": v.after, "noise": r2(v.noise), "remove": NOISES.iter().zip(v.remove).filter(|x| x.1).map(|x| x.0.0).collect::<Vec<_>>(),
        "quality": QUALITIES[v.quality.min(3)].0, "clarity": r2(v.clarity), "warmth": r2(v.warmth), "closeness": r2(v.close), "evenness": r2(v.even),
        "sounds_like": STYLES[v.style.min(STYLES.len() - 1)].0, "amount": r2(v.amount), "pitch": r2(v.pitch), "body": r2(v.body),
    })
}

fn track_json(h: &dyn Host, i: usize) -> Value {
    let d = doc(h);
    let t = &d.tracks[i];
    let mut v = json!({ "id": t.id, "name": t.name, "kind": if t.group { "Group" } else { t.kind.name() }, "volume_db": r2(t.volume), "pan": r2(t.pan), "heard": d.heard(i) });
    let mut put = |k: &str, x: Value, plain: bool| {
        if !plain {
            v[k] = x;
        }
    };
    put("mute", json!(true), !t.mute);
    put("solo", json!(true), !t.solo);
    put("locked", json!(true), !t.locked);
    put("frozen", json!(true), !t.frozen);
    put("mono", json!(true), !t.mono);
    put("flip", json!(true), !t.flip);
    put("delay_ms", r2(t.delay), t.delay == 0.0);
    put("into", json!(t.into.and_then(|g| d.track_index(g)).map(|g| &d.tracks[g].name)), t.into.is_none());
    put("quick", json!(FIXES.iter().zip(t.fixes).filter(|f| f.1.0).map(|f| (f.0.0.to_string(), r2(f.1.1))).collect::<Map<_, _>>()), !t.fixes.iter().any(|f| f.0));
    put("sends", json!(d.buses.iter().enumerate().filter(|(b, _)| t.send(*b) > 0.0).map(|(b, x)| (x.name.clone(), r2(t.send(b)))).collect::<Map<_, _>>()), t.sends.iter().all(|s| *s <= 0.0));
    put("voice", voice_json(&t.voice), t.kind != Kind::Voice || t.group || !t.voice.changed());
    put("effects", json!(t.effects.iter().map(|e| effect_json(h, e)).collect::<Vec<_>>()), t.effects.is_empty());
    put("lines", json!(t.lines.iter().filter(|l| !l.points.is_empty()).map(|l| json!({ "what": line_name(d, t, l.of), "points": l.points.iter().map(|p| json!([r3(p.0), r2(p.1)])).collect::<Vec<_>>() })).collect::<Vec<_>>()), t.lines.iter().all(|l| l.points.is_empty()));
    put("sounds", json!(t.sounds.iter().map(|s| sound_json(h, s)).collect::<Vec<_>>()), t.group);
    v
}

fn mark_json(m: &SoundMark) -> Value {
    let mut v = json!({ "kind": (["marker", "chapter", "region"][m.kind as usize]), "at": r3(m.at), "name": m.name });
    if m.kind == MarkKind::Region {
        v["len"] = r3(m.len);
    }
    v
}

fn overview(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    if text(args, "track").is_some() {
        let i = track_arg(doc(h), args)?;
        return Ok(track_json(h, i));
    }
    h.sound_step("");
    let steps = h.sound_steps();
    let (names, at): (Vec<String>, usize) = (steps.names().map(String::from).collect(), steps.at());
    let d = doc(h);
    let heard: usize = d.words.iter().map(|w| w.words.len()).sum();
    Ok(json!({
        "length": r3(d.length()),
        "tracks": (0..d.tracks.len()).map(|i| track_json(h, i)).collect::<Vec<_>>(),
        "buses": d.buses.iter().map(|b| json!({ "name": b.name, "volume_db": r2(b.volume), "mute": b.mute, "effects": b.effects.iter().map(|e| effect_json(h, e)).collect::<Vec<_>>() })).collect::<Vec<_>>(),
        "master": { "volume_db": r2(d.master.volume), "effects": d.master.effects.iter().map(|e| effect_json(h, e)).collect::<Vec<_>>() },
        "marks": d.marks.iter().map(mark_json).collect::<Vec<_>>(),
        "target": format!("{} ({} LUFS)", TARGETS[d.target.min(4)].0, TARGETS[d.target.min(4)].1),
        "tempo": r2(d.tempo), "key": format!("{} {}", KEYS[d.key % 12], SCALES[d.scale.min(3)].0), "crossfade": d.crossfade, "mix": (["A", "B", "C"][d.mix.min(2)]),
        "words_written_down": heard, "people": d.people,
        "steps": { "now": at + 1, "names": names },
        "note": "Times are seconds. Values that are as usual are left out.",
    }))
}

// ---------------------------------------------------------------------------------
// Changing it

/// Does something to the edit as one step; all or nothing.
fn change(h: &mut dyn Host, name: &str, f: impl FnOnce(&mut SoundEdit) -> Result<(), String>) -> Result<(), String> {
    h.sound_step("");
    let mut d = doc(h).clone();
    f(&mut d)?;
    if d != h.project().sound {
        h.project_mut().sound = d;
        h.sound_step(name);
    }
    Ok(())
}

/// What there is now that wasn't before.
fn new_ones(was: &SoundEdit, h: &dyn Host, v: &mut Value) {
    let d = doc(h);
    let tracks: Vec<&str> = d.tracks.iter().filter(|t| was.track_index(t.id).is_none()).map(|t| t.name.as_str()).collect();
    if !tracks.is_empty() {
        v["new_tracks"] = json!(tracks);
    }
    let sounds: Vec<Value> = d.tracks.iter().flat_map(|t| t.sounds.iter().map(move |s| (t, s))).filter(|(_, s)| was.sound(s.id).is_none()).take(60).map(|(t, s)| json!({ "id": s.id, "name": s.name, "track": t.name, "start": r3(s.start), "end": r3(s.end()) })).collect();
    if !sounds.is_empty() {
        v["new_sounds"] = json!(sounds);
    }
}

fn apply(h: &mut dyn Host, name: &str, f: deeds::Apply) -> Result<Value, String> {
    h.sound_step("");
    let was = doc(h).clone();
    let mut d = was.clone();
    let mut added: Vec<Id> = Vec::new();
    let said = {
        let p = h.project_mut();
        let mut add = |path: &Path, name: &str| {
            let id = deeds::add_file(&mut p.media, path, name, MediaKind::Audio, "");
            added.push(id);
            id
        };
        f(&mut d, &mut add)?
    };
    // How long the new files are, for the media list.
    for id in added {
        if let Some(m) = h.project_mut().media.iter_mut().find(|m| m.id == id)
            && !m.probed
            && let Ok(x) = pcm::store().media_now(&m.path)
        {
            m.duration_secs = Some(x.secs());
        }
    }
    h.project_mut().sound = d;
    h.sound_step(name);
    let mut v = json!({ "done": said });
    new_ones(&was, h, &mut v);
    Ok(v)
}

fn later(run: impl FnOnce(&Work) -> Result<After, String> + Send + 'static) -> Result<Answer, String> {
    Ok(Answer::Later(Slow { run: Box::new(run) }))
}

/// A job of `halos-audio` on the edit as it is now.
fn deed(h: &dyn Host, d: Deed) -> Result<Answer, String> {
    let (now, files) = (doc(h).clone(), files(h));
    later(move |w| {
        let name = d.name();
        let f = d.work(&now, &files, w)?;
        Ok(Box::new(move |h| apply(h, name, f)))
    })
}

pub fn call(h: &mut dyn Host, name: &str, args: &Value) -> Result<Value, String> {
    match begin(h, name, args)? {
        Answer::Now(v) => Ok(v),
        Answer::Later(s) => (s.run)(&Work::default())?(h),
    }
}

/// Does it, or says what has to be worked on first.
pub fn begin(h: &mut dyn Host, name: &str, args: &Value) -> Result<Answer, String> {
    let def = list().into_iter().find(|t| t.name == name).ok_or_else(|| format!("no tool {name}"))?;
    if let (Some(a), Some(p)) = (args.as_object(), def.schema["properties"].as_object())
        && let Some(k) = a.keys().find(|k| !p.contains_key(*k))
    {
        return Err(format!("{name} has no `{k}`: {}", p.keys().map(String::as_str).collect::<Vec<_>>().join(", ")));
    }
    let args = &typed(&def.schema["properties"], args)?;
    let now = match name {
        "get_sound_edit" => overview(h, args)?,
        "sound_add" => return add(h, args),
        "sound_edit" => return edit(h, args),
        "sound_set" => return set(h, args),
        "sound_track" => track(h, args)?,
        "sound_voice" => return voice(h, args),
        "sound_change_voice" => return change_voice(h, args),
        "sound_effect" => effect(h, args)?,
        "sound_line" => line(h, args)?,
        "sound_mix" => mix(h, args)?,
        "sound_do" => return job(h, args),
        "sound_text" => return words(h, args),
        "sound_takes" => return takes(h, args),
        "sound_notes" => return notes(h, args),
        "sound_repair" => return repair(h, args),
        "sound_mark" => mark(h, args)?,
        "sound_measure" => return measured(h, args),
        "sound_look" => return look(h, args),
        "sound_save" => return save_it(h, args),
        "sound_batch" => return batch(h, args),
        "sound_library" => return library(h, args),
        "sound_undo" => undo(h, args)?,
        "sound_play" => {
            let d = doc(h);
            let sound = text(args, "sound").map(|s| sound_named(d, s)).transpose()?;
            let track = match sound {
                Some(id) => d.find(id).map(|f| f.0),
                None => text(args, "track").map(|t| track_named(d, t)).transpose()?,
            };
            h.sound_show(track, sound, secs(args, "at")?, on(args, "play")?)?;
            json!({ "shown": true })
        }
        _ => return Err(format!("no tool {name}")),
    };
    Ok(Answer::Now(now))
}

fn undo(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    h.sound_step("");
    let steps = h.sound_steps();
    let n = steps.names().count();
    let (said, d) = if let Some(k) = num(args, "to", 1.0, n.max(1) as f64)? {
        (format!("Step {k}"), steps.go(k as usize - 1).ok_or("There is no such step")?)
    } else if on(args, "redo")? == Some(true) {
        steps.redo().ok_or("Nothing to redo")?
    } else {
        steps.undo().ok_or("Nothing to undo")?
    };
    let (at, now) = (steps.at() + 1, steps.names().nth(steps.at()).unwrap_or_default().to_string());
    let p = h.project_mut();
    p.sound = d;
    p.restore_used_media();
    Ok(json!({ "did": said, "now_at_step": at, "step": now }))
}

fn speaker_named(name: &str) -> Result<speech::Speaker, String> {
    let all = speech::speakers();
    if all.is_empty() {
        return Err("this computer has no voices".into());
    }
    let k = one_of("speaker", name, all.iter().map(|s| s.name.as_str()))?;
    Ok(all[k].clone())
}

fn add(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    let d = doc(h);
    let on_track = text(args, "track").map(|t| track_named(d, t)).transpose()?;
    if let Some(t) = on_track.map(|i| &d.tracks[i])
        && (t.group || t.locked)
    {
        return Err(format!("{} {}", t.name, if t.group { "is a group: it has no sounds of its own" } else { "is locked" }));
    }
    let at = secs(args, "at")?.unwrap_or(on_track.map_or(0.0, |i| d.tracks[i].end()));
    let track = on_track.map(|i| d.tracks[i].id);
    let given = ["files", "media", "library", "describe", "speak", "from_video"].iter().filter(|k| get(args, k).is_some()).count();
    if given != 1 {
        return Err("give one of `files`, `media`, `library`, `describe`, `speak` or `from_video`".into());
    }
    if get(args, "files").is_some() || get(args, "media").is_some() {
        let mut list = strings(args, "files")?.iter().map(|f| there(f)).collect::<Result<Vec<_>, _>>()?;
        if let Some(m) = text(args, "media") {
            let id = media_named(h, m)?;
            list.push(h.project().media(id).map(|m| PathBuf::from(&m.path)).ok_or("It isn't there any more")?);
        }
        if list.is_empty() {
            return Err("`files` is empty".into());
        }
        return deed(h, Deed::Import { files: list, at, track });
    }
    if let Some(l) = text(args, "library") {
        if let Some(item) = synth::named(l) {
            return deed(h, Deed::Make { item, wish: synth::Wish::default(), at, track });
        }
        let mine = h.shelf().mine.iter().find(|p| Path::new(p).file_stem().is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(l))).cloned();
        let file = mine.ok_or_else(|| format!("no sound \"{l}\" in the library: sound_library what:\"sounds\" lists them, or use `describe`"))?;
        return deed(h, Deed::Import { files: vec![there(&file)?], at, track });
    }
    if let Some(t) = text(args, "describe") {
        let (item, wish) = synth::asked(t).ok_or("I don't know a sound like that: say what it is, like rain, whoosh, door, piano, birds (sound_library what:\"sounds\")")?;
        return deed(h, Deed::Make { item, wish, at, track });
    }
    if let Some(t) = text(args, "speak") {
        let mood = text(args, "mood").map_or(Ok(0), |m| one_of("mood", m, speech::MOODS))?;
        let speed = num(args, "speed", 50.0, 200.0)?.unwrap_or(100.0) as f32;
        let t = t.to_string();
        let voice = text(args, "voice").unwrap_or_default().to_string();
        if voice.eq_ignore_ascii_case("mine") {
            let (now, files) = (doc(h).clone(), files(h));
            return later(move |w| {
                let (who, me) = deeds::my_voice(&deeds::voice_files(&now, &files))?;
                let d = Deed::Speak { text: t, who, mood, speed, me: Some(me), at, track };
                let f = d.work(&now, &files, w)?;
                Ok(Box::new(move |h| apply(h, "Text to voice", f)))
            });
        }
        let who = if voice.is_empty() { speech::speakers().into_iter().next().ok_or("this computer has no voices")? } else { speaker_named(&voice)? };
        return deed(h, Deed::Speak { text: t, who, mood, speed, me: None, at, track });
    }
    if on(args, "from_video")? != Some(true) {
        return Err("`from_video` must be true".into());
    }
    let p = h.project();
    let (seq, media) = (p.sequences[p.edit_index().ok_or("There is no video edit")?].clone(), p.media.clone());
    later(move |w| {
        deeds::read_video(&seq, &media, w)?;
        Ok(Box::new(move |h| {
            apply(h, "Sound of the video edit", Box::new(move |d, _| match deeds::from_video(d, &seq, &media) {
                0 => Err("The video edit has no sound yet".into()),
                n => Ok(format!("{n} {} from the video edit", if n == 1 { "sound" } else { "sounds" })),
            }))
        }))
    })
}

fn edit(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    let d = doc(h);
    let action = need_str(args, "action")?.to_string();
    let close = on(args, "close")?;
    if action.ends_with("_part") {
        let (a, b) = part(args)?.ok_or("give `from` and `to` in seconds")?;
        let b = b.min(d.length());
        if b <= a {
            return Err(format!("the sound edit ends at {:.2} s", d.length()));
        }
        let mut tracks = strings(args, "tracks")?;
        tracks.extend(strings(args, "track")?);
        let span: Vec<usize> = tracks.iter().map(|t| track_named(d, t)).collect::<Result<_, _>>()?;
        let at = secs(args, "at")?;
        let was = d.clone();
        let name = ["Deleted a part", "Kept only a part", "Silenced a part", "Copied a part"][one_of("action", &action, ["delete_part", "keep_part", "silence_part", "copy_part"])?];
        change(h, name, |d| {
            let any = match action.as_str() {
                "delete_part" => d.remove_range(&span, a, b, close.unwrap_or(true)),
                "silence_part" => d.remove_range(&span, a, b, false),
                "keep_part" if span.is_empty() => d.keep_range(&[], a, b),
                "keep_part" => d.keep_part(&span, a, b),
                _ => {
                    let c = d.copy_range(&span, a, b);
                    let at = at.ok_or("copy_part needs `at`, where the copy goes")?;
                    let room = c.iter().any(|(i, s)| d.tracks[*i].sounds.iter().any(|o| o.start < at + s.end() - 1e-6 && o.end() > at + 1e-6));
                    !d.paste(&c, at, None, room).is_empty()
                }
            };
            if any { Ok(()) } else { Err("There is no sound in that part (or it is locked)".into()) }
        })?;
        let mut v = json!({ "done": name, "length": r3(doc(h).length()) });
        new_ones(&was, h, &mut v);
        return Ok(Answer::Now(v));
    }
    let was = d.clone();
    let name = match action.as_str() {
        "cut" => {
            let t = need_secs(args, "at")?;
            let ids = if get(args, "sound").is_none() && get(args, "sounds").is_none() && get(args, "track").is_none() { d.tracks.iter().flat_map(|t| &t.sounds).map(|s| s.id).collect() } else { need_sounds(d, args)? };
            change(h, "Cut", |d| if ids.iter().filter_map(|id| d.cut(*id, t)).count() == 0 { Err(format!("no sound to cut at {t} s")) } else { Ok(()) })?;
            "Cut"
        }
        "delete" => {
            let ids = open_sounds(d, args)?;
            change(h, "Deleted", |d| if d.delete(&ids, close.unwrap_or(false)) == 0 { Err("It is locked".into()) } else { Ok(()) })?;
            "Deleted"
        }
        "move" => {
            let ids = open_sounds(d, args)?;
            let by = num(args, "by", -1e6, 1e6)?.unwrap_or(0.0);
            let down = num(args, "down", -200.0, 200.0)?.unwrap_or(0.0) as isize;
            if by == 0.0 && down == 0 {
                return Err("give `by` (seconds) and/or `down` (tracks)".into());
            }
            change(h, "Moved", |d| if d.move_by(&ids, by, down) { Ok(()) } else { Err("There is no room there: off the tracks, or onto a group or locked track".into()) })?;
            "Moved"
        }
        "copy" => {
            let ids = need_sounds(d, args)?;
            let mut c: Vec<(usize, Sound)> = ids.iter().filter_map(|id| d.find(*id)).map(|(t, k)| (t, d.tracks[t].sounds[k].clone())).collect();
            let from = c.iter().map(|c| c.1.start).fold(f64::INFINITY, f64::min);
            let end = c.iter().map(|c| c.1.end()).fold(0.0, f64::max);
            let at = secs(args, "at")?.unwrap_or(end);
            c.iter_mut().for_each(|(_, s)| {
                s.start -= from;
                s.locked = false;
            });
            change(h, "Copied", |d| {
                let room = c.iter().any(|(i, s)| d.tracks[*i].sounds.iter().any(|o| o.start < at + s.end() - 1e-6 && o.end() > at + 1e-6));
                if d.paste(&c, at, None, room).is_empty() { Err("This track can't take it".into()) } else { Ok(()) }
            })?;
            "Copied"
        }
        "join" => {
            let mut ids = open_sounds(d, args)?;
            ids.sort_by(|a, b| d.sound(*a).map_or(0.0, |s| s.start).total_cmp(&d.sound(*b).map_or(0.0, |s| s.start)));
            if ids.len() == 1 {
                let (t, k) = d.find(ids[0]).ok_or("It isn't there any more")?;
                ids.push(d.tracks[t].sounds.get(k + 1).ok_or("There is nothing after it to join")?.id);
            }
            // Cut ones just grow together; others become one new file.
            let mut one = d.clone();
            let grown = ids[1..].iter().all(|n| {
                let Some((t, k)) = one.find(ids[0]) else { return false };
                one.tracks[t].sounds.get(k + 1).is_some_and(|s| s.id == *n) && one.join(ids[0]).is_ok()
            });
            if !grown {
                return deed(h, Deed::One { sounds: ids });
            }
            change(h, "Joined", |d| {
                *d = one;
                Ok(())
            })?;
            "Joined"
        }
        a => return Err(format!("no action \"{a}\": cut, delete, move, copy, join, delete_part, keep_part, silence_part, copy_part")),
    };
    let mut v = json!({ "done": name });
    new_ones(&was, h, &mut v);
    Ok(Answer::Now(v))
}

/// What a sound is, for stretching it.
const KEEPS: [&str; 4] = ["Voice", "Music", "Drums", "Tape"];

fn set(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    // Unlocking works on locked ones.
    let ids = if on(args, "lock")? == Some(false) { need_sounds(doc(h), args)? } else { open_sounds(doc(h), args)? };
    let small = |k: &str, lo: f64, hi: f64| num(args, k, lo, hi).map(|v| v.map(|v| v as f32));
    let (volume, pitch, speed) = (small("volume_db", -60.0, 36.0)?, small("pitch", -24.0, 24.0)?, small("speed", 5.0, 2000.0)?);
    let (fade_in, fade_out) = (small("fade_in", 0.0, 3600.0)?, small("fade_out", 0.0, 3600.0)?);
    let shape = text(args, "shape").map(|s| one_of("shape", s, SHAPES)).transpose()?;
    let keep = text(args, "keep").map(|s| one_of("kind", s, KEEPS)).transpose()?;
    let sides = text(args, "sides").map(|s| one_of("sides", s, SIDES)).transpose()?;
    let (reverse, mute, repeat, lock) = (on(args, "reverse")?, on(args, "mute")?, on(args, "repeat")?, on(args, "lock")?);
    let (start, first, last) = (secs(args, "start")?, secs(args, "trim_start")?, secs(args, "trim_end")?);
    if ids.len() > 1 && (start.is_some() || get(args, "file").is_some()) {
        return Err("`start` and `file` are for one sound at a time".into());
    }
    // How long the files are, so nothing is let play on past its end.
    let files = files(h);
    let whole = |s: &Sound| files.get(&s.media).and_then(|f| pcm::store().media_now(f).ok()).map(|p| p.secs());
    if let Some(f) = text(args, "file") {
        let path = there(f)?;
        let p = pcm::store().media_now(f)?;
        let name = path.file_stem().map_or("Sound".into(), |n| n.to_string_lossy().into_owned());
        let file = path.file_name().map_or(name.clone(), |n| n.to_string_lossy().into_owned());
        let media = add_media(h, &path, &file);
        change(h, "Replaced", |d| if d.swap_file(ids[0], media, &name, p.secs()) { Ok(()) } else { Err("It isn't there any more".into()) })?;
    }
    change(h, "", |d| {
        for id in &ids {
            let (t, k) = d.find(*id).ok_or("It isn't there any more")?;
            let s = &mut d.tracks[t].sounds[k];
            if let Some(v) = repeat { s.repeat = v }
            if let Some(v) = speed { s.set_speed(v) }
            if let Some(v) = first {
                if v >= s.end() {
                    return Err(format!("{} ends at {:.2} s, before `trim_start`", s.name, s.end()));
                }
                // Not before its file begins.
                let v = if s.repeat || s.reverse { v } else { v.max(s.start - s.offset / s.rate()) };
                s.trim_start(v.max(0.0));
            }
            if let Some(v) = last {
                if v <= s.start {
                    return Err(format!("{} starts at {:.2} s, after `trim_end`", s.name, s.start));
                }
                let most = if s.repeat { f64::MAX } else if s.reverse { s.end() + s.offset / s.rate() } else { whole(s).map_or(s.end(), |w| s.start + (w - s.offset) / s.rate()) };
                s.trim_end(v.min(most.max(s.start + MIN_LEN)));
            }
            if let Some(v) = start { s.start = v }
            if let Some(v) = volume { s.volume = v }
            if let Some(v) = pitch { s.pitch = v }
            if let Some(v) = shape { s.shape = v }
            if let Some(v) = keep { s.stretch = v }
            if let Some(v) = sides { s.sides = v }
            if let Some(v) = reverse { s.reverse = v }
            if let Some(v) = mute { s.muted = v }
            if let Some(v) = lock { s.locked = v }
            if let Some(v) = text(args, "name") { s.name = v.into() }
            // Together they fit in it.
            if let Some(v) = fade_in { s.fade_in = v.min(s.len as f32); s.fade_out = s.fade_out.min(s.len as f32 - s.fade_in) }
            if let Some(v) = fade_out { s.fade_out = v.min(s.len as f32); s.fade_in = s.fade_in.min(s.len as f32 - s.fade_out) }
        }
        d.tracks.iter_mut().for_each(SoundTrack::sort);
        Ok(())
    })?;
    let d = doc(h);
    Ok(Answer::Now(json!({ "sounds": ids.iter().filter_map(|id| d.sound(*id)).map(|s| sound_json(h, s)).collect::<Vec<_>>() })))
}

fn kind_arg(args: &Value) -> Result<Option<Kind>, String> {
    text(args, "kind").map(|k| one_of("kind", k, Kind::ALL.map(Kind::name)).map(|i| Kind::ALL[i])).transpose()
}

fn track(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let action = text(args, "action").unwrap_or("set");
    let d = doc(h);
    let i = match action {
        "add" => 0,
        "group" if get(args, "track").is_none() => 0,
        _ => track_arg(d, args)?,
    };
    let kind = kind_arg(args)?;
    let to = num(args, "to", 1.0, d.tracks.len().max(1) as f64)?.map(|v| v as usize - 1);
    let into = match text(args, "into") {
        None => None,
        Some("") => Some(None),
        Some(g) => {
            let g = track_named(d, g)?;
            if !d.tracks[g].group {
                return Err(format!("{} isn't a group: make one with action:\"group\"", d.tracks[g].name));
            }
            Some(Some(d.tracks[g].id))
        }
    };
    let sends = match get(args, "sends") {
        None => Vec::new(),
        Some(v) => v.as_object().ok_or("`sends` must be {\"Reverb\": 20}")?.iter().map(|(k, v)| Ok((one_of("shared effect", k, d.buses.iter().map(|b| b.name.as_str()))?, v.as_f64().ok_or("a send is a percentage, 0 to 100")?.clamp(0.0, 100.0) as f32))).collect::<Result<Vec<_>, String>>()?,
    };
    let quick = match get(args, "quick") {
        None => Vec::new(),
        Some(v) => v.as_object().ok_or("`quick` must be {\"Duck\": 60}")?.iter().map(|(k, v)| {
            let k = one_of("quick fix", k, FIXES.map(|f| f.0))?;
            Ok((k, match v { Value::Bool(b) => (*b, None), v => { let x = v.as_f64().ok_or("a quick fix is a percentage, true or false")?.clamp(0.0, 100.0) as f32; (x > 0.0, Some(x)) } }))
        }).collect::<Result<Vec<_>, String>>()?,
    };
    let small = |k: &str, lo: f64, hi: f64| num(args, k, lo, hi).map(|v| v.map(|v| v as f32));
    let (volume, pan, delay) = (small("volume_db", -60.0, 12.0)?, small("pan", -100.0, 100.0)?, small("delay_ms", -500.0, 500.0)?);
    let (mute, solo, lock, freeze, mono, flip) = (on(args, "mute")?, on(args, "solo")?, on(args, "lock")?, on(args, "freeze")?, on(args, "mono")?, on(args, "flip")?);
    let color = crate::tools::color_arg(args, "color")?;
    let mut at = i;
    let name = match action { "set" => "", "add" => "Added a track", "remove" => "Removed a track", "duplicate" => "Duplicated a track", "move" => "Moved a track", "group" => "Added a group", a => return Err(format!("no action \"{a}\": set, add, remove, duplicate, move, group")) };
    change(h, name, |d| {
        match action {
            "add" => at = d.add_track(text(args, "name").unwrap_or(kind.unwrap_or_default().name()), kind.unwrap_or_default()),
            "remove" => {
                d.remove_track(i);
                return Ok(());
            }
            "duplicate" => at = d.duplicate_track(i),
            "move" => {
                at = to.ok_or("move needs `to` (1 = top)")?;
                let t = d.tracks.remove(i);
                d.tracks.insert(at, t);
            }
            "group" => at = d.add_group(i),
            _ => {}
        }
        let t = &mut d.tracks[at];
        if action != "add" && let Some(n) = text(args, "name") {
            t.name = n.into();
        }
        if let Some(v) = kind { t.kind = v }
        if let Some(c) = color { t.color = Some([c[0], c[1], c[2]]) }
        if let Some(v) = volume { t.volume = v }
        if let Some(v) = pan { t.pan = v }
        if let Some(v) = delay { t.delay = v }
        if let Some(v) = mute { t.mute = v }
        if let Some(v) = solo { t.solo = v }
        if let Some(v) = lock { t.locked = v }
        if let Some(v) = freeze { t.frozen = v }
        if let Some(v) = mono { t.mono = v }
        if let Some(v) = flip { t.flip = v }
        for (b, v) in &sends {
            t.set_send(*b, *v);
        }
        for (k, (on, v)) in &quick {
            t.fixes[*k].0 = *on;
            if let Some(v) = v.filter(|v| *v > 0.0) {
                t.fixes[*k].1 = v;
            }
        }
        if let Some(g) = into {
            if t.group {
                return Err("a group can't go into another".into());
            }
            t.into = g;
        }
        Ok(())
    })?;
    if action == "remove" {
        return Ok(json!({ "removed": true, "tracks": doc(h).tracks.iter().map(|t| &t.name).collect::<Vec<_>>() }));
    }
    Ok(track_json(h, at))
}

fn change_voice(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    use halos_voice::voices::VOICES;
    let d = doc(h);
    let named = ["sound", "sounds", "track"].iter().any(|k| get(args, k).is_some());
    let sounds = if named {
        open_sounds(d, args)?
    } else {
        let all: Vec<&SoundTrack> = d.tracks.iter().filter(|t| t.kind == Kind::Voice && !t.group && !t.sounds.is_empty()).collect();
        let [only] = all[..] else {
            return Err(format!("say which `track` or `sounds`: {}", if all.is_empty() { "there is no voice track".into() } else { all.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", ") }));
        };
        open_sounds(d, &json!({ "track": only.name }))?
    };
    let voice = one_of("voice", need_str(args, "voice")?, VOICES.iter().map(|v| v.name))?;
    let pitch = num(args, "pitch", -12.0, 12.0)?.unwrap_or(0.0) as f32;
    let same_pitch = on(args, "keep_pitch")? == Some(true);
    let left = halos_voice::to_download();
    if left > 0 && on(args, "download")? != Some(true) {
        return Err(format!("the Advance Voice Changer needs its part of Halos Encore (the AI models of Halos) first: a download of {} MB, once, from huggingface.co and nuget.org (RVC, ContentVec and Microsoft's ONNX Runtime). Ask the user, then call again with download:true", left.div_ceil(1_000_000)));
    }
    deed(h, Deed::ChangeVoice { sounds, voice, pitch, same_pitch })
}

fn voice(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    let d = doc(h);
    let all: Vec<usize> = if on(args, "everyone")? == Some(true) { (0..d.tracks.len()).filter(|i| d.tracks[*i].kind == Kind::Voice && !d.tracks[*i].group).collect() } else {
        let voices: Vec<usize> = (0..d.tracks.len()).filter(|i| d.tracks[*i].kind == Kind::Voice && !d.tracks[*i].group).collect();
        // The only voice there is needs no name.
        if get(args, "track").is_none() && voices.len() == 1 { voices } else { vec![track_arg(d, args)?] }
    };
    if all.is_empty() {
        return Err("there is no voice track".into());
    }
    if let Some(i) = all.iter().find(|i| d.tracks[**i].kind != Kind::Voice) {
        return Err(format!("{} is a {} track: only voice tracks have this (sound_track kind:\"Voice\")", d.tracks[*i].name, d.tracks[*i].kind.name()));
    }
    let ids: Vec<Id> = all.iter().map(|i| d.tracks[*i].id).collect();
    if let Some(v) = get(args, "learn_noise").filter(|v| **v != json!(false)) {
        return deed(h, Deed::LearnNoise { track: ids[0], part: if v.is_object() { part(v)? } else { None } });
    }
    if let Some(l) = text(args, "like").map(String::from) {
        let like = recording(h, &l)?;
        return deed(h, Deed::MatchVoice { track: ids[0], like });
    }
    let level = match get(args, "noise") {
        Some(Value::String(t)) => Some(LEVELS[one_of("level", t, LEVELS.map(|l| l.0))?].1),
        Some(_) => num(args, "noise", 0.0, 100.0)?.map(|v| v as f32),
        None => None,
    };
    let remove = match get(args, "remove") {
        None => None,
        Some(_) => {
            let mut r = [false; NOISES.len()];
            for x in strings(args, "remove")? {
                r[one_of("noise", &x, NOISES.map(|x| x.0))?] = true;
            }
            Some(r)
        }
    };
    let quality = text(args, "quality").map(|q| one_of("quality", q, QUALITIES.map(|q| q.0))).transpose()?;
    let style = text(args, "sounds_like").map(|q| one_of("sound", q, STYLES.map(|q| q.0))).transpose()?;
    let kept = match text(args, "use") {
        None => None,
        Some(k) => {
            let v = &h.shelf().voices;
            let i = one_of("kept voice", k, v.iter().map(|v| v.0.as_str()))?;
            Some(v[i].1.clone())
        }
    };
    let small = |k: &str, lo: f64, hi: f64| num(args, k, lo, hi).map(|v| v.map(|v| v as f32));
    let (clarity, warmth, close, even, amount) = (small("clarity", 0.0, 100.0)?, small("warmth", 0.0, 100.0)?, small("closeness", 0.0, 100.0)?, small("evenness", 0.0, 100.0)?, small("amount", 0.0, 100.0)?);
    let (pitch, body) = (small("pitch", -12.0, 12.0)?, small("body", -12.0, 12.0)?);
    let (fix, reset, after) = (on(args, "fix")?, on(args, "reset")?, on(args, "after")?);
    change(h, if fix == Some(true) { "Fix My Voice" } else { "" }, |d| {
        for id in &ids {
            let i = d.track_index(*id).ok_or("It isn't there any more")?;
            let v = &mut d.tracks[i].voice;
            let was = v.clone();
            if reset == Some(true) { *v = Voice::default() }
            if let Some(k) = &kept { *v = k.clone() }
            if fix == Some(true) { v.fix() }
            if let Some(q) = quality { v.set_quality(q) }
            if let Some(s) = style { v.set_style(s) }
            if let Some(x) = level { v.noise = x }
            if let Some(x) = remove {
                v.remove = x;
                // Named noises should go, also when it was off.
                if v.noise == 0.0 && level.is_none() && x.contains(&true) { v.noise = 70.0 }
            }
            for (x, to) in [(clarity, &mut v.clarity), (warmth, &mut v.warmth), (close, &mut v.close), (even, &mut v.even), (amount, &mut v.amount), (pitch, &mut v.pitch), (body, &mut v.body)] {
                if let Some(x) = x { *to = x }
            }
            // A voice that is changed is heard with the changes.
            if *v != was { v.after = true }
            if let Some(x) = after { v.after = x }
        }
        Ok(())
    })?;
    if let Some(n) = text(args, "save_as").map(str::trim).filter(|n| !n.is_empty()) {
        let v = doc(h).tracks[all[0]].voice.clone();
        let shelf = h.shelf();
        shelf.voices.retain(|x| x.0 != n);
        shelf.voices.push((n.into(), v));
        shelf.save()?;
    }
    let d = doc(h);
    Ok(Answer::Now(json!({ "voices": all.iter().map(|i| json!({ "track": d.tracks[*i].name, "voice": voice_json(&d.tracks[*i].voice) })).collect::<Vec<_>>() })))
}

/// "Host", "bus:Reverb" or "master".
fn rack_arg(d: &SoundEdit, args: &Value) -> Result<Rack, String> {
    let w = need_str(args, "on")?;
    if w.eq_ignore_ascii_case("master") {
        return Ok(Rack::Master);
    }
    if let Some(b) = w.strip_prefix("bus:") {
        return Ok(Rack::Bus(one_of("shared effect", b, d.buses.iter().map(|b| b.name.as_str()))?));
    }
    Ok(Rack::Track(track_named(d, w)?))
}

/// An effect that is there: by number, or by name.
fn effect_at(list: &[SoundEffect], name: &str) -> Result<usize, String> {
    if let Ok(k) = name.trim().parse::<usize>()
        && (1..=list.len()).contains(&k)
    {
        return Ok(k - 1);
    }
    one_of("effect here", name, list.iter().map(SoundEffect::name))
}

/// Sets controls by name; says what is wrong with a name or a value.
fn set_controls(e: &mut SoundEffect, params: &Map<String, Value>) -> Result<(), String> {
    let all: Vec<(String, f32, f32)> = controls(e).into_iter().map(|c| (c.0, c.1, c.2)).collect();
    for (k, v) in params {
        let i = one_of(&format!("control of {}", e.name()), k, all.iter().map(|c| c.0.as_str()))?;
        let v = v.as_f64().ok_or_else(|| format!("{k} must be a number"))? as f32;
        let (_, lo, hi) = all[i];
        if !(lo..=hi).contains(&v) {
            return Err(format!("{k} goes from {lo} to {hi}"));
        }
        e.values[i] = v;
    }
    Ok(())
}

fn effect(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let rack = rack_arg(doc(h), args)?;
    let name = need_str(args, "effect")?.to_string();
    let action = text(args, "action").unwrap_or("add").to_string();
    let plugin = h.shelf().plugins.iter().find(|p| p.name.eq_ignore_ascii_case(&name)).cloned();
    let like = text(args, "like").map(String::from).map(|l| recording(h, &l)).transpose()?;
    let enabled = on(args, "enabled")?;
    let params = match get(args, "params") {
        None => Map::new(),
        Some(v) => v.as_object().ok_or("`params` must be {\"Control\": value}")?.clone(),
    };
    let to = num(args, "to", 1.0, 200.0)?.map(|v| v as usize - 1);
    let label = match action.as_str() { "add" => "Added an effect", "remove" => "Removed an effect", "move" => "Moved an effect", "set" => "", a => return Err(format!("no action \"{a}\": add, set, remove, move")) };
    let mut at = 0;
    change(h, label, |d| {
        let list = d.rack_mut(rack).ok_or("It isn't there any more")?;
        if action == "add" {
            let mut e = match plugin {
                Some(p) => {
                    let mut e = SoundEffect::new(PLUGIN);
                    e.values = p.controls.iter().map(|c| c.4).collect();
                    e.plugin = Some(p);
                    e
                }
                None => SoundEffect::new(effect_named(&name).filter(|k| *k != PLUGIN).ok_or_else(|| format!("no effect \"{name}\": sound_library what:\"effects\" lists them"))?),
            };
            e.on = true;
            at = to.unwrap_or(list.len()).min(list.len());
            list.insert(at, e);
        } else {
            at = effect_at(list, &name)?;
        }
        match action.as_str() {
            "remove" => {
                let id = list.remove(at).id;
                // Its lines go with it.
                if let Rack::Track(i) = rack {
                    d.tracks[i].lines.retain(|l| !matches!(l.of, LineOf::Effect(e, _) if e == id));
                }
                return Ok(());
            }
            "move" => {
                let e = list.remove(at);
                at = to.ok_or("move needs `to` (1 = first)")?.min(list.len());
                list.insert(at, e);
            }
            _ => {}
        }
        let e = &mut list[at];
        if let Some(p) = text(args, "preset") {
            let all = presets(e.kind);
            e.values = all[one_of("preset", p, all.iter().map(|p| p.0))?].1.clone();
        }
        set_controls(e, &params)?;
        if let Some(v) = enabled { e.on = v }
        if like.is_some() { e.like = like }
        Ok(())
    })?;
    let list = doc(h).rack(rack).ok_or("It isn't there any more")?;
    let mut v = json!({ "effects": list.iter().map(|e| effect_json(h, e)).collect::<Vec<_>>() });
    if action != "remove" {
        v["at"] = json!(at + 1);
        // These do nothing until they know what to follow.
        if list[at].like.is_none() && matches!(list[at].name(), "Match Tone" | "Match Room" | "Real Room") {
            v["note"] = json!("Give `like` (a sound, media or file) with action:\"set\": it follows that recording");
        }
    }
    Ok(v)
}

fn line(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let d = doc(h);
    let i = track_arg(d, args)?;
    let t = &d.tracks[i];
    let what = need_str(args, "what")?;
    let (of, lo, hi) = match what.to_lowercase().as_str() {
        "volume" => (LineOf::Volume, -60.0, 12.0),
        "pan" => (LineOf::Pan, -100.0, 100.0),
        "mute" => (LineOf::Mute, 0.0, 1.0),
        "clarity" => (LineOf::Clarity, 0.0, 100.0),
        w => match what.split_once(':') {
            Some((s, b)) if s.eq_ignore_ascii_case("send") => (LineOf::Send(one_of("shared effect", b, d.buses.iter().map(|b| b.name.as_str()))?), 0.0, 100.0),
            Some((e, c)) => {
                let e = &t.effects[effect_at(&t.effects, e)?];
                let all = controls(e);
                let k = one_of("control", c, all.iter().map(|c| c.0.as_str()))?;
                (LineOf::Effect(e.id, k), all[k].1, all[k].2)
            }
            None => return Err(format!("no line \"{w}\": volume, pan, mute, clarity, send:NAME or EFFECT:CONTROL")),
        },
    };
    let clear = on(args, "clear")? == Some(true);
    let mut points: Vec<(f64, f32)> = Vec::new();
    if let Some(v) = get(args, "points") {
        for p in v.as_array().ok_or("`points` must be [[seconds, value], ...]")? {
            let (Some(at), Some(v)) = (p.get(0).and_then(seconds), p.get(1).and_then(Value::as_f64)) else { return Err("`points` must be [[seconds, value], ...]".into()) };
            let v = v as f32;
            if !(lo..=hi).contains(&v) {
                return Err(format!("{what} goes from {lo} to {hi}"));
            }
            points.push((at, v));
        }
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    if points.is_empty() && !clear {
        return Err("give `points` or `clear`:true".into());
    }
    change(h, if clear && points.is_empty() { "Cleared a line" } else { "Drew a line" }, |d| {
        let l = d.tracks[i].line_mut(of);
        if clear {
            l.clear();
        }
        if let (Some(a), Some(b)) = (points.first(), points.last()) {
            l.retain(|p| p.0 < a.0 || p.0 > b.0);
            l.extend(&points);
            l.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        d.tracks[i].lines.retain(|l| !l.points.is_empty());
        Ok(())
    })?;
    Ok(json!({ "track": doc(h).tracks[i].name, "what": what, "points": doc(h).tracks[i].line(of).unwrap_or_default().iter().map(|p| json!([r3(p.0), r2(p.1)])).collect::<Vec<_>>() }))
}

fn mix(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let target = text(args, "target").map(|t| one_of("target", t, TARGETS.map(|t| t.0))).transpose()?;
    let tempo = num(args, "tempo", 20.0, 300.0)?;
    let key = match text(args, "key") {
        None => None,
        Some(k) => {
            let (note, scale) = k.trim().split_once(' ').unwrap_or((k.trim(), "Major"));
            Some((one_of("note", note, KEYS)?, one_of("scale", scale, SCALES.map(|s| s.0))?))
        }
    };
    let crossfade = on(args, "crossfade")?;
    let which = text(args, "mix").map(|m| one_of("mix", m, ["A", "B", "C"])).transpose()?;
    let master = num(args, "master_db", -60.0, 12.0)?;
    let empty = json!({});
    let bus = get(args, "bus").unwrap_or(&empty);
    change(h, "", |d| {
        if let Some(m) = which { d.use_mix(m) }
        if let Some(t) = target { d.target = t }
        if let Some(t) = tempo { d.tempo = t as f32 }
        if let Some((k, s)) = key { (d.key, d.scale) = (k, s) }
        if let Some(v) = crossfade { d.crossfade = v }
        if let Some(v) = master { d.master.volume = v as f32 }
        let name = text(bus, "name");
        let b = match (text(bus, "add"), name) {
            (Some(e), n) => {
                let k = effect_named(e).filter(|k| *k != PLUGIN).ok_or_else(|| format!("no effect \"{e}\""))?;
                d.add_bus(n.unwrap_or(EFFECTS[k].name), k)
            }
            (None, Some(n)) => one_of("shared effect", n, d.buses.iter().map(|b| b.name.as_str()))?,
            (None, None) if get(args, "bus").is_some() => return Err("`bus` needs `name` or `add`".into()),
            _ => return Ok(()),
        };
        if on(bus, "remove")? == Some(true) {
            d.remove_bus(b);
            return Ok(());
        }
        if let Some(v) = num(bus, "volume_db", -60.0, 12.0)? { d.buses[b].volume = v as f32 }
        if let Some(v) = on(bus, "mute")? { d.buses[b].mute = v }
        Ok(())
    })?;
    let mut v = overview(h, &json!({}))?;
    for k in ["tracks", "steps", "marks", "note", "words_written_down", "people"] {
        v.as_object_mut().map(|o| o.remove(k));
    }
    Ok(v)
}

fn job(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    let d = doc(h);
    let job = need_str(args, "job")?;
    if d.tracks.iter().all(|t| t.sounds.is_empty()) {
        return Err("the sound edit is empty: sound_add something first".into());
    }
    let one = || -> Result<Id, String> { need_sounds(d, args).map(|v| v[0]) };
    let deed_ = match job {
        "match_loudness" => Deed::MatchLoudness,
        "finish" => Deed::Finish,
        "duck" => {
            let mut n = 0;
            change(h, "Duck music under voice", |d| {
                n = d.duck();
                if n == 0 { Err("There is no music or other sound to turn down".into()) } else { Ok(()) }
            })?;
            return Ok(Answer::Now(json!({ "tracks_that_go_quiet_under_voices": n, "note": "How much: sound_track quick:{\"Duck\":50}" })));
        }
        "normalize" => Deed::Normalize { sounds: open_sounds(d, args)?, to: num(args, "to_db", -60.0, 0.0)?.unwrap_or(-1.0) as f32 },
        "remove_silence" => {
            let sounds = open_sounds(d, args)?;
            let below = match num(args, "below_db", -90.0, 0.0)? {
                Some(v) => v as f32,
                None => {
                    let s = d.sound(sounds[0]).ok_or("It isn't there any more")?;
                    measure::quiet_level(&*deeds::file_of(&files(h), s.media)?).clamp(-70.0, -10.0)
                }
            };
            Deed::Silence { sounds, below, longer: num(args, "longer", 0.05, 60.0)?.unwrap_or(0.6), keep: num(args, "keep", 0.0, 10.0)?.unwrap_or(0.2) }
        }
        "cut_pauses" => Deed::CutPauses { sounds: open_sounds(d, args)? },
        "line_up" => {
            let mut sounds = sounds_arg(d, args)?;
            if sounds.is_empty() {
                sounds = d.tracks.iter().filter(|t| t.kind == Kind::Voice).filter_map(|t| t.sounds.first()).map(|s| s.id).collect();
            }
            Deed::LineUp { sounds }
        }
        "split" => Deed::Split { sound: one()?, way: text(args, "way").map_or(Ok(0), |w| one_of("way", w, ["voice_and_music", "instruments", "speakers", "film"]))?, people: num(args, "people", 0.0, 12.0)?.unwrap_or(0.0) as usize },
        "make_one" => Deed::One { sounds: open_sounds(d, args)? },
        "chapters" => Deed::Chapters,
        "find_tempo" => Deed::Tempo { sound: one()? },
        "to_beat" => Deed::ToBeat { sound: open_sounds(d, args)?[0] },
        "find_key" => Deed::Key { sound: one()? },
        "keep" => {
            let (id, now, files) = (one()?, d.clone(), files(h));
            return later(move |w| {
                let (path, name) = deeds::keep_mine(&now, &files, id, w)?;
                Ok(Box::new(move |h| {
                    let path = path.to_string_lossy().into_owned();
                    let shelf = h.shelf();
                    shelf.mine.push(path.clone());
                    shelf.save()?;
                    Ok(json!({ "kept": name, "file": path }))
                }))
            });
        }
        j => return Err(format!("no job \"{j}\": match_loudness, finish, duck, normalize, remove_silence, cut_pauses, line_up, split, make_one, chapters, find_tempo, to_beat, find_key, keep")),
    };
    debug_assert!(split::WAYS.len() == 4);
    deed(h, deed_)
}

// ---------------------------------------------------------------------------------
// Text

const SAID: [(&str, Said); 3] = [("um", Said::Filler), ("pause", Said::Pause), ("again", Said::Retake)];

fn word_id(t: &str) -> Option<(usize, usize)> {
    let (a, b) = t.trim().split_once(':')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

/// The words meant by `words`, `find` or `kind`: (list, word).
fn words_arg(d: &SoundEdit, args: &Value) -> Result<Vec<(usize, usize)>, String> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for w in strings(args, "words")? {
        let bad = || format!("no word \"{w}\": ids are like \"0:12\" or \"0:12-0:19\" (sound_text read)");
        let (a, b) = match w.split_once('-') { Some((a, b)) => (word_id(a), word_id(b)), None => (word_id(&w), word_id(&w)) };
        let ((la, a), (lb, b)) = (a.ok_or_else(bad)?, b.ok_or_else(bad)?);
        if la != lb || a > b || d.words.get(la).is_none_or(|l| b >= l.words.len()) {
            return Err(bad());
        }
        out.extend((a..=b).map(|k| (la, k)));
    }
    if let Some(f) = text(args, "find") {
        let key = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        let want: Vec<String> = f.split_whitespace().map(key).filter(|w| !w.is_empty()).collect();
        if want.is_empty() {
            return Err("`find` is empty".into());
        }
        let n = out.len();
        for (l, list) in d.words.iter().enumerate() {
            // Pauses in between don't matter.
            let said: Vec<usize> = (0..list.words.len()).filter(|k| list.words[*k].kind != Said::Pause).collect();
            for at in said.windows(want.len()) {
                if at.iter().zip(&want).all(|(k, w)| key(&list.words[*k].text) == *w) {
                    out.extend((at[0]..=at[at.len() - 1]).map(|k| (l, k)));
                }
            }
        }
        if out.len() == n {
            return Err(format!("nobody says \"{f}\""));
        }
    }
    if let Some((a, b)) = part(args)? {
        let inside: Vec<(usize, usize)> = d.heard_words().iter().filter(|h| !h.cut && h.start < b && h.end > a).map(|h| (h.list, h.word)).collect();
        if out.is_empty() { out = inside } else { out.retain(|w| inside.contains(w)) }
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

fn need_words(d: &SoundEdit, args: &Value) -> Result<Vec<(usize, usize)>, String> {
    let v = words_arg(d, args)?;
    if v.is_empty() { Err("say which words: `words`, `find` or `from`/`to`".into()) } else { Ok(v) }
}

fn read(d: &SoundEdit, args: &Value) -> Result<Value, String> {
    let range = part(args)?;
    let mut lines = Vec::new();
    for l in d.spoken() {
        let (from, to) = (l.words[0].start, l.words[l.words.len() - 1].end);
        if range.is_some_and(|(a, b)| from > b || to < a) {
            continue;
        }
        let say = |k: usize| { let w = &d.words[l.list].words[k]; if w.kind == Said::Pause { format!("[pause {:.1}s]", w.end - w.start) } else { w.text.clone() } };
        let heard: Vec<String> = l.words.iter().filter(|w| !w.cut).map(|w| say(w.word)).collect();
        let mut v = json!({ "who": d.person(l.who), "track": d.tracks[l.track].name, "from": r3(from), "to": r3(to), "words": format!("{0}:{1}-{0}:{2}", l.list, l.words[0].word, l.words[l.words.len() - 1].word), "text": heard.join(" ") });
        let cut: Vec<String> = l.words.iter().filter(|w| w.cut).map(|w| format!("{}:{} {}", l.list, w.word, say(w.word))).collect();
        if !cut.is_empty() {
            v["cut"] = json!(cut);
        }
        lines.push(v);
    }
    let kinds: Map<String, Value> = SAID.iter().map(|(n, k)| { let (all, cut) = d.count_said(*k); (n.to_string(), json!({ "found": all, "cut": cut })) }).collect();
    Ok(json!({ "lines": lines, "counts": kinds, "note": if d.words.is_empty() { "No words yet: action:\"hear\" writes them down" } else { "Words in a line are numbered one after another, with pauses" } }))
}

fn words(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    let d = doc(h);
    let action = need_str(args, "action")?;
    match action {
        "hear" => {
            let mut sounds = sounds_arg(d, args)?;
            if sounds.is_empty() {
                sounds = d.tracks.iter().filter(|t| t.kind == Kind::Voice).flat_map(|t| &t.sounds).map(|s| s.id).collect();
            }
            if sounds.is_empty() {
                return Err("there is no voice track: give `sounds` or `track`".into());
            }
            let model = speech::best();
            let (now, files, language) = (d.clone(), files(h), text(args, "language").unwrap_or_default().to_string());
            later(move |w| {
                let f = Deed::Hear { sounds, model, language }.work(&now, &files, w)?;
                Ok(Box::new(move |h| {
                    let mut v = apply(h, "Write down the words", f)?;
                    v["heard_by"] = json!(model.map_or("Windows (English only as good as a good microphone; the encore tool can get a model that hears much better: speech_to_text or speech_to_text_best, if the user agrees)", |m| m.name));
                    v["read"] = read(doc(h), &json!({}))?;
                    Ok(v)
                }))
            })
        }
        "read" => Ok(Answer::Now(read(d, args)?)),
        "cut" | "restore" => {
            let cut = action == "cut";
            let kind = text(args, "kind").map(|k| one_of("kind", k, SAID.map(|s| s.0)).map(|k| SAID[k].1)).transpose()?;
            let picked = if kind.is_some() { Vec::new() } else { need_words(d, args)? };
            let mut n = 0;
            change(h, if cut { "Cut words" } else { "Brought words back" }, |d| {
                if let Some(k) = kind {
                    n = d.cut_said(k, cut);
                }
                for list in 0..d.words.len() {
                    let ws: Vec<usize> = picked.iter().filter(|w| w.0 == list).map(|w| w.1).collect();
                    n += if cut { d.cut_words(list, &ws) } else { ws.iter().filter(|w| d.restore_word(list, **w)).count() };
                }
                if n == 0 { Err(if cut { "They are already cut, or there are none" } else { "None of them can come back (they aren't cut, or what is around them is gone)" }.into()) } else { Ok(()) }
            })?;
            Ok(Answer::Now(json!({ if cut { "cut" } else { "restored" }: n, "length": r3(doc(h).length()) })))
        }
        "say_instead" => {
            let w = need_words(d, args)?;
            let [(list, word)] = w[..] else { return Err("one word at a time (cut the others)".into()) };
            deed(h, Deed::FixWord { media: d.words[list].media, word, text: need_str(args, "text")?.into() })
        }
        "correct" => {
            let w = need_words(d, args)?;
            let new: Vec<String> = need_str(args, "text")?.split_whitespace().map(String::from).collect();
            if new.is_empty() {
                return Err("`text` is empty".into());
            }
            change(h, "Corrected a word", |d| {
                let (list, a) = w[0];
                let words = std::sync::Arc::make_mut(&mut d.words[list].words);
                // As many as there were: what is over goes to the last one.
                for (k, (_, i)) in w.iter().enumerate() {
                    words[*i].text = if k + 1 == w.len() { new.get(k..).map_or(String::new(), |r| r.join(" ")) } else { new.get(k).cloned().unwrap_or_default() };
                }
                if words[a].text.is_empty() { Err("more words than new ones".into()) } else { Ok(()) }
            })?;
            Ok(Answer::Now(read(doc(h), args)?))
        }
        "speaker" => {
            let w = need_words(d, args)?;
            let who = need_str(args, "who")?.trim().to_string();
            change(h, "Changed who speaks", |d| {
                let k = (0..d.people.len().max(1)).find(|k| d.person(*k).eq_ignore_ascii_case(&who)).unwrap_or_else(|| {
                    if d.people.is_empty() {
                        d.people.push(String::new());
                    }
                    d.people.push(who.clone());
                    d.people.len() - 1
                });
                // Each run of words at once.
                let mut from = w[0];
                for (i, x) in w.iter().enumerate() {
                    if w.get(i + 1).is_none_or(|n| *n != (x.0, x.1 + 1)) {
                        d.words[from.0].set_speaker(from.1, x.1 + 1, k);
                        from = w.get(i + 1).copied().unwrap_or(from);
                    }
                }
                Ok(())
            })?;
            Ok(Answer::Now(read(doc(h), &json!({}))?))
        }
        "rename" => {
            let (who, name) = (need_str(args, "who")?.to_string(), need_str(args, "name")?.to_string());
            change(h, "Named a speaker", |d| {
                let most = d.words.iter().flat_map(|w| &w.who).map(|w| w.1 + 1).max().unwrap_or(1).max(d.people.len());
                let k = (0..most).find(|k| d.person(*k).eq_ignore_ascii_case(who.trim())).ok_or_else(|| format!("no speaker \"{who}\": {}", (0..most).map(|k| d.person(k)).collect::<Vec<_>>().join(", ")))?;
                if d.people.len() <= k {
                    d.people.resize(k + 1, String::new());
                }
                d.people[k] = name.clone();
                Ok(())
            })?;
            Ok(Answer::Now(json!({ "people": doc(h).people })))
        }
        "captions" => {
            let cues = sound_text::captions(d);
            if cues.is_empty() {
                return Err("There are no words yet: action:\"hear\" first".into());
            }
            let i = h.project_mut().ensure_edit();
            h.use_sequence(i);
            let seq = &h.project().sequences[i];
            // A second time they take the place of the first.
            let old = seq.tracks.iter().find(|t| t.name == halos_core::subtitles::TRACK && t.kind == halos_core::TrackKind::Video).map(|t| t.id);
            let (add, track, n) = halos_core::subtitles::import(seq, &cues, 0, &halos_core::subtitles::style());
            h.apply(old.map_or(add.clone(), |t| halos_core::Edit::Batch(vec![add, halos_core::Edit::RemoveTrack { track: t }]))).map_err(|e| e.to_string())?;
            Ok(Answer::Now(json!({ "captions": n, "track": track })))
        }
        "export" => {
            let path = PathBuf::from(need_str(args, "path")?);
            let cues = sound_text::captions(d);
            if cues.is_empty() {
                return Err("There are no words yet: action:\"hear\" first".into());
            }
            let t = match path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
                Some("srt") => sound_text::srt(&cues),
                Some("vtt") => sound_text::vtt(&cues),
                Some("txt") => sound_text::transcript(d),
                _ => return Err("`path` must end in .txt, .srt or .vtt".into()),
            };
            std::fs::write(&path, t).map_err(|e| format!("can't write {}: {e}", path.display()))?;
            Ok(Answer::Now(json!({ "saved": path })))
        }
        "say_again" => {
            let lines = get(args, "lines").and_then(Value::as_array).ok_or("say_again needs `lines` [{from,to,text}]")?;
            let lines = lines.iter().map(|l| Ok((need_secs(l, "from")?, need_secs(l, "to")?, need_str(l, "text")?.to_string()))).collect::<Result<Vec<_>, String>>()?;
            let who = match text(args, "voice") { Some(v) => speaker_named(v)?, None => speech::speakers().into_iter().next().ok_or("this computer has no voices")? };
            deed(h, Deed::SayAgain { lines, who })
        }
        a => Err(format!("no action \"{a}\": hear, read, cut, restore, say_instead, correct, speaker, rename, captions, export, say_again")),
    }
}

// ---------------------------------------------------------------------------------
// Takes, notes, repairs, markers

fn one_sound(d: &SoundEdit, args: &Value) -> Result<Id, String> {
    sound_named(d, need_str(args, "sound")?)
}

fn takes(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    let id = open_sounds(doc(h), args).and_then(|_| one_sound(doc(h), args))?;
    let action = need_str(args, "action")?;
    let count = doc(h).sound(id).map_or(0, |s| s.takes.len());
    let take = num(args, "take", 1.0, count.max(1) as f64)?.map(|v| v as usize - 1);
    match action {
        "add" => {
            let offset = num(args, "offset", 0.0, 1e6)?;
            let other = text(args, "other").map(|o| sound_named(doc(h), o)).transpose()?;
            if other == Some(id) {
                return Err("`other` must be another sound".into());
            }
            let name = text(args, "name").map(String::from);
            let (media, offset) = match other {
                Some(o) => {
                    // What it plays at the same moment, so they stay in time.
                    let d = doc(h);
                    let (s, o) = (d.sound(id).expect("found"), d.sound(o).expect("found"));
                    let same = o.start < s.end() && o.end() > s.start;
                    (o.media, offset.unwrap_or(if same { (o.offset + (s.start - o.start) * o.rate()).max(0.0) } else { o.offset }))
                }
                None => {
                    let f = text(args, "file").or(text(args, "media")).ok_or("add needs `file`, `media` or `other`")?.to_string();
                    (recording(h, &f)?, offset.unwrap_or(0.0))
                }
            };
            change(h, "Added a take", |d| {
                d.add_take(id, name.as_deref(), media, offset).ok_or("It isn't there any more")?;
                if let Some(o) = other {
                    d.delete(&[o], false);
                }
                Ok(())
            })?;
        }
        "use" => {
            let k = take.ok_or("use needs `take` (1 = first)")?;
            if count == 0 {
                return Err("it has only one take: action:\"add\" gives it more".into());
            }
            let range = part(args)?;
            change(h, "Picked a take", |d| {
                let s = d.sound_mut(id).ok_or("It isn't there any more")?;
                match range {
                    None => s.use_take(k),
                    Some((a, b)) => {
                        let (x, y) = (((a - s.start) / s.len).clamp(0.0, 1.0) as f32, ((b - s.start) / s.len).clamp(0.0, 1.0) as f32);
                        if y <= x {
                            return Err(format!("the sound is from {:.2} to {:.2} s", s.start, s.end()));
                        }
                        s.use_take_in(x, y, k);
                    }
                }
                Ok(())
            })?;
        }
        "best" => return deed(h, Deed::BestTake { sound: id }),
        "remove" => {
            let k = take.ok_or("remove needs `take` (1 = first)")?;
            if count < 2 {
                return Err("the last take stays".into());
            }
            change(h, "Removed a take", |d| {
                d.sound_mut(id).ok_or("It isn't there any more")?.remove_take(k);
                Ok(())
            })?;
        }
        "blend" => {
            let v = on(args, "on")?.ok_or("blend needs `on`")?;
            change(h, "", |d| {
                d.sound_mut(id).ok_or("It isn't there any more")?.hard_joins = !v;
                Ok(())
            })?;
        }
        a => return Err(format!("no action \"{a}\": add, use, best, remove, blend")),
    }
    let s = doc(h).sound(id).ok_or("It isn't there any more")?;
    Ok(Answer::Now(sound_json(h, s)))
}

fn notes_json(d: &SoundEdit, id: Id) -> Value {
    let Some(s) = d.sound(id) else { return Value::Null };
    let name = |p: f32| format!("{}{}", KEYS[(p.round() as i32).rem_euclid(12) as usize], (p.round() as i32).div_euclid(12) - 1);
    json!({
        "sound": s.name, "steady": r2(s.steady), "key": format!("{} {}", KEYS[d.key % 12], SCALES[d.scale.min(3)].0),
        "notes": s.notes.iter().enumerate().map(|(k, n)| json!({ "note": k + 1, "at": r3(s.heard_at(n.at)), "len": r3(n.len / s.rate()), "pitch": r2(n.pitch), "sung": name(n.pitch), "to": r2(n.to) })).collect::<Vec<_>>(),
    })
}

fn notes(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    let id = one_sound(doc(h), args)?;
    let action = need_str(args, "action")?;
    if action != "read" {
        open_sounds(doc(h), args)?;
    }
    let steady = num(args, "steady", 0.0, 100.0)?.map(|v| v as f32);
    let strength = num(args, "strength", 0.0, 100.0)?.unwrap_or(100.0) as f32;
    match action {
        "read" => {}
        "find" | "tune" if action == "find" || doc(h).sound(id).is_some_and(|s| s.notes.is_empty()) => {
            let tune = action == "tune";
            let (now, files) = (doc(h).clone(), files(h));
            return later(move |w| {
                let f = Deed::Notes { sound: id }.work(&now, &files, w)?;
                Ok(Box::new(move |h| {
                    apply(h, "Find the notes", f)?;
                    if tune {
                        tune_all(h, id, strength, steady)?;
                    }
                    Ok(notes_json(doc(h), id))
                }))
            });
        }
        "tune" => tune_all(h, id, strength, steady)?,
        "set" => {
            let list = get(args, "notes").and_then(Value::as_array).cloned().unwrap_or_default();
            change(h, "Moved notes", |d| {
                let s = d.sound_mut(id).ok_or("It isn't there any more")?;
                for x in &list {
                    let k = num(x, "note", 1.0, s.notes.len().max(1) as f64)?.ok_or("each needs `note` (1 = first)")? as usize - 1;
                    let n = s.notes.get_mut(k).ok_or("find its notes first: action:\"find\"")?;
                    n.to = match (num(x, "to", 0.0, 127.0)?, num(x, "by", -24.0, 24.0)?) {
                        (Some(t), _) => t as f32,
                        (None, Some(b)) => n.to + b as f32,
                        _ => return Err("each needs `to` or `by`".into()),
                    };
                }
                if let Some(v) = steady { s.steady = v }
                Ok(())
            })?;
        }
        "clear" => change(h, "Put the notes back", |d| {
            let s = d.sound_mut(id).ok_or("It isn't there any more")?;
            s.notes.clear();
            s.steady = 0.0;
            Ok(())
        })?,
        a => return Err(format!("no action \"{a}\": find, read, tune, set, clear")),
    }
    Ok(Answer::Now(notes_json(doc(h), id)))
}

fn tune_all(h: &mut dyn Host, id: Id, strength: f32, steady: Option<f32>) -> Result<(), String> {
    change(h, "Tuned", |d| {
        let (key, scale) = (d.key, d.scale);
        let s = d.sound_mut(id).ok_or("It isn't there any more")?;
        deeds::tune(s, key, scale, strength);
        if let Some(v) = steady { s.steady = v }
        Ok(())
    })
}

fn repair(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    let id = open_sounds(doc(h), args)?[0];
    let s = doc(h).sound(id).ok_or("It isn't there any more")?.clone();
    if on(args, "undo")? == Some(true) {
        change(h, "Took repairs off", |d| {
            d.sound_mut(id).ok_or("It isn't there any more")?.mends.clear();
            Ok(())
        })?;
        return Ok(Answer::Now(json!({ "repairs": 0 })));
    }
    if s.takes.len() > 1 && s.parts.len() > 1 {
        return Err("It is made of several takes: sound_do make_one first".into());
    }
    let how = [MendKind::Heal, MendKind::Quieter, MendKind::Only][text(args, "how").map_or(Ok(0), |w| one_of("way", w, ["heal", "quieter", "take_out"]))?];
    let by = num(args, "db", -60.0, -0.1)?.unwrap_or(-12.0) as f32;
    let areas = get(args, "areas").and_then(Value::as_array).ok_or("give `areas` [{from,to,low,high}]")?;
    let mut shapes = Vec::new();
    for a in areas {
        let (from, to) = part(a)?.ok_or("each area needs `from` and `to`")?;
        let (x, y) = (from.max(s.start), to.min(s.end()));
        if y <= x {
            return Err(format!("{} plays from {:.2} to {:.2} s", s.name, s.start, s.end()));
        }
        let (lo, hi) = (num(a, "low", 0.0, 24000.0)?.unwrap_or(20.0) as f32, num(a, "high", 0.0, 24000.0)?.unwrap_or(20000.0) as f32);
        if hi <= lo {
            return Err("`high` must be above `low`".into());
        }
        let (x, y) = (s.source_at(x), s.source_at(y));
        shapes.push(Mend { db: by, ..Mend::area(x.min(y), x.max(y), lo.max(20.0), hi) });
    }
    if shapes.is_empty() {
        return Err("`areas` is empty".into());
    }
    let done = move |h: &mut dyn Host, shapes: Vec<Mend>| -> Result<Value, String> {
        let n = shapes.len();
        let mut new = None;
        change(h, ["Healed a noise", "Turned a noise down", "Took a noise out"][how as usize], |d| {
            new = d.mend(id, shapes, how)?;
            Ok(())
        })?;
        Ok(json!({ "repaired": n, "new_track": new.map(|t| doc(h).tracks[t].name.clone()) }))
    };
    if on(args, "alike")? != Some(true) {
        return Ok(Answer::Now(done(h, shapes)?));
    }
    let files = files(h);
    later(move |_| {
        let p = deeds::file_of(&files, s.media)?;
        let m = &shapes[0].shape;
        let (t, hz) = ((m[0].0 + m[1].0) / 2.0, (m[0].1 * m[2].1).sqrt());
        let more = spectrum::alike(&p, t, hz, s.offset, s.offset + s.len * s.rate());
        // Its own area stays as it was given.
        shapes.extend(more.into_iter().filter(|f| f.1 < m_from(&shapes[0]) || f.0 > m_to(&shapes[0])).map(|(a, b, lo, hi)| Mend { db: by, ..Mend::area(a, b, lo, hi) }).collect::<Vec<_>>());
        Ok(Box::new(move |h| done(h, shapes)))
    })
}

fn m_from(m: &Mend) -> f64 {
    m.shape.iter().map(|p| p.0).fold(f64::INFINITY, f64::min)
}

fn m_to(m: &Mend) -> f64 {
    m.shape.iter().map(|p| p.0).fold(0.0, f64::max)
}

fn mark(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let action = need_str(args, "action")?;
    let kind = text(args, "kind").map(|k| one_of("kind", k, ["marker", "chapter", "region"])).transpose()?.map(|k| [MarkKind::Marker, MarkKind::Chapter, MarkKind::Region][k]);
    let (at, len, name) = (secs(args, "at")?, num(args, "len", 0.01, 1e6)?, text(args, "name"));
    let which = |d: &SoundEdit| -> Result<usize, String> {
        let m = get(args, "mark").ok_or("missing `mark` (name or number)")?;
        let m = m.as_str().map_or_else(|| m.to_string(), String::from);
        if let Some(i) = d.marks.iter().position(|x| x.name.eq_ignore_ascii_case(m.trim())) {
            return Ok(i);
        }
        m.trim().parse::<usize>().ok().filter(|k| (1..=d.marks.len()).contains(k)).map(|k| k - 1).ok_or_else(|| format!("no marker \"{m}\": {}", d.marks.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ")))
    };
    match action {
        "add" => {
            let at = at.ok_or("add needs `at`, in seconds")?;
            let kind = kind.unwrap_or(MarkKind::Marker);
            change(h, "", |d| {
                d.add_mark(kind, at, if kind == MarkKind::Region { len.unwrap_or(5.0) } else { 0.0 }, name);
                Ok(())
            })?;
        }
        "set" => change(h, "", |d| {
            let i = which(d)?;
            let m = &mut d.marks[i];
            if let Some(v) = at { m.at = v }
            if let Some(v) = name { m.name = v.into() }
            if let Some(v) = kind { m.kind = v }
            if m.kind == MarkKind::Region { m.len = len.unwrap_or(m.len.max(0.1)) }
            d.marks.sort_by(|a, b| a.at.total_cmp(&b.at));
            Ok(())
        })?,
        "remove" => change(h, "", |d| {
            let i = which(d)?;
            d.marks.remove(i);
            Ok(())
        })?,
        "clear" => change(h, "Cleared the markers", |d| {
            d.marks.retain(|m| kind.is_some_and(|k| k != m.kind));
            Ok(())
        })?,
        "read_file" => {
            let p = need_str(args, "path")?;
            let t = std::fs::read(p).map_err(|e| format!("can't read {p}: {e}"))?;
            let new = sound_text::read_marks(&String::from_utf8_lossy(&t))?;
            change(h, "Added markers", |d| {
                d.marks.extend(new);
                d.marks.sort_by(|a, b| a.at.total_cmp(&b.at));
                Ok(())
            })?;
        }
        "write_file" => {
            let p = need_str(args, "path")?;
            std::fs::write(p, sound_text::marks_text(&doc(h).marks)).map_err(|e| format!("can't write {p}: {e}"))?;
        }
        a => return Err(format!("no action \"{a}\": add, set, remove, clear, read_file, write_file")),
    }
    Ok(json!({ "marks": doc(h).marks.iter().map(mark_json).collect::<Vec<_>>() }))
}

// ---------------------------------------------------------------------------------
// Listening, looking, saving

fn measured(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    let (d, files) = (doc(h).clone(), files(h));
    if d.tracks.iter().all(|t| t.sounds.is_empty()) {
        return Err("the sound edit is empty: sound_add something first".into());
    }
    let range = part(args)?.map(|(a, b)| (a, b.min(d.length())));
    if range.is_some_and(|(a, b)| b <= a) {
        return Err(format!("the sound edit ends at {:.2} s", d.length()));
    }
    let step = num(args, "step", 1.0, 3600.0)?.unwrap_or(1.0);
    let fix = match get(args, "fix") {
        None | Some(Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(Vec::new()),
        Some(_) => Some(strings(args, "fix")?),
    };
    let look = on(args, "problems")?.unwrap_or(true) || fix.is_some();
    later(move |w| {
        let m = measure::mix(&d, &files, range, w)?;
        let found = if look { measure::problems(&d, &files, Some(&m).filter(|_| range.is_none()), w)? } else { Vec::new() };
        let from = range.map_or(0.0, |r| r.0);
        let goal = TARGETS[d.target.min(4)];
        let mut v = json!({
            "length": r3(m.secs), "loudness_lufs": r2(m.lufs), "loudest_lufs": r2(m.loudest), "range_lu": r2(m.range), "peak_dbtp": r2(m.peak), "average_db": r2(m.rms), "quietest_db": r2(m.noise),
            "clipped_samples": m.cut, "left_right_together": r2(m.together), "off_center_percent": r2(m.off_center),
            "target": { "for": goal.0, "lufs": goal.1, "off_by_lu": r2(m.lufs - goal.1) },
            "levels": m.line.iter().enumerate().step_by(step.round() as usize).take(600).map(|(k, l)| json!([r3(from + k as f64), r2(*l)])).collect::<Vec<_>>(),
        });
        if look {
            v["problems"] = json!(found.iter().map(|p| {
                let (name, about) = p.what.name();
                json!({ "problem": name, "about": about, "track": p.track.and_then(|t| d.track_index(t)).map(|i| &d.tracks[i].name), "sound": p.sound.and_then(|s| d.sound(s)).map(|s| &s.name), "times": p.places.len(), "at": p.places.iter().take(20).map(|t| r3(*t)).collect::<Vec<_>>() })
            }).collect::<Vec<_>>());
        }
        let Some(names) = fix else { return Ok(Box::new(move |_| Ok(v))) };
        let mut todo = found.clone();
        if !names.is_empty() {
            let mut keep = Vec::new();
            for n in &names {
                one_of("problem", n, found.iter().map(|p| p.what.name().0))?;
                keep.push(n.to_lowercase());
            }
            todo.retain(|p| keep.iter().any(|k| *k == p.what.name().0.to_lowercase()));
        }
        if todo.is_empty() {
            v["fixed"] = json!("Nothing to fix");
            return Ok(Box::new(move |_| Ok(v)));
        }
        let f = Deed::FixAll { problems: todo }.work(&d, &files, w)?;
        Ok(Box::new(move |h| {
            v["fixed"] = apply(h, "Fix problems", f)?["done"].take();
            v["note"] = json!("The numbers are from before the fix: measure again to hear the difference");
            Ok(v)
        }))
    })
}

fn look(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    let (d, files) = (doc(h).clone(), files(h));
    let one = text(args, "sound").map(|s| sound_named(&d, s)).transpose()?.and_then(|id| d.sound(id).cloned());
    let (lo, hi) = one.as_ref().map_or((0.0, d.length()), |s| (s.start, s.end()));
    let (a, b) = part(args)?.unwrap_or((lo, hi));
    let (a, b) = (a.max(lo), b.min(hi));
    if b - a < 0.01 {
        return Err(if hi <= 0.0 { "the sound edit is empty: sound_add something first".into() } else { format!("there is sound from {lo:.2} to {hi:.2} s") });
    }
    if b - a > 600.0 {
        return Err("at most 10 minutes at once".into());
    }
    let (wide, high) = (num(args, "width", 200.0, 1600.0)?.unwrap_or(1000.0) as usize, num(args, "height", 100.0, 800.0)?.unwrap_or(400.0) as usize);
    later(move |w| {
        let (p, x, y, back) = match &one {
            Some(s) => {
                let (x, y) = (s.source_at(a), s.source_at(b));
                (deeds::file_of(&files, s.media)?, x.min(y), x.max(y), s.reverse)
            }
            None => {
                let mut all: Vec<S> = Vec::new();
                measure::render(&d, &files, Some((a, b)), w, |x| {
                    all.extend_from_slice(x);
                    Ok(())
                })?;
                (pcm::held(&all)?, 0.0, b - a, false)
            }
        };
        let g = spectrum::picture(&p, x, y, wide, high);
        let mut px = vec![0u8; wide * high * 4];
        for (i, v) in g.iter().enumerate() {
            let i = if back { i / wide * wide + wide - 1 - i % wide } else { i };
            // Dark, orange, white: like the page shows a voice.
            let u = *v as f32 / 255.0;
            let c = [(u * 2.0).min(1.0), ((u - 0.25) * 1.5).clamp(0.0, 1.0), ((u - 0.6) * 2.5).clamp(0.0, 1.0)];
            px[i * 4..i * 4 + 4].copy_from_slice(&[(c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8, 255]);
        }
        let png = crate::base64(&halos_core::paint::png(&px, wide as u32, high as u32));
        let peak = db(p.peak_between(x, y));
        let v = json!({ "png": png, "width": wide, "height": high, "from": r3(a), "to": r3(b), "seconds_per_pixel": (b - a) / wide as f64, "hz_from_top": (0..=10).map(|k| spectrum::hz_at(1.0 - k as f32 / 10.0).round()).collect::<Vec<_>>(), "highest_peak_db": r2(peak) });
        Ok(Box::new(move |_| Ok(v)))
    })
}

fn save_it(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    let (mut d, files) = (doc(h).clone(), files(h));
    if d.tracks.iter().all(|t| t.sounds.is_empty()) {
        return Err("the sound edit is empty: sound_add something first".into());
    }
    if on(args, "to_video")? == Some(true) {
        let name = save::file_name(&h.project().name);
        return later(move |w| {
            let (path, secs) = deeds::finished(&d, &files, &name, w)?;
            Ok(Box::new(move |h| {
                let name = path.file_stem().map_or("Audio Edit".into(), |n| n.to_string_lossy().into_owned());
                let media = add_media(h, &path, &format!("{name}.wav"));
                if let Some(m) = h.project_mut().media_mut(media) {
                    m.duration_secs = Some(secs);
                }
                let i = h.project_mut().ensure_edit();
                h.use_sequence(i);
                let e = deeds::to_video(&h.project().sequences[i], doc(h), media, &name, secs);
                h.apply(e).map_err(|e| e.to_string())?;
                Ok(json!({ "on_track": deeds::FINISHED, "file": path, "length": r3(secs), "note": "On the video edit now (undo takes it off again)" }))
            }))
        });
    }
    let path = PathBuf::from(need_str(args, "path")?);
    let ext = path.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase());
    let format = save::format_named(&ext).ok_or("`path` must end in .wav, .flac, .mp3, .m4a, .ogg or .opus")?;
    let what = [save::What::Mix, save::What::Tracks, save::What::Chapters][text(args, "what").map_or(Ok(0), |w| one_of("kind", w, ["mix", "tracks", "chapters"]))?];
    if path.exists() && on(args, "overwrite")? != Some(true) && what == save::What::Mix {
        return Err(format!("{} is there already: another path, or overwrite:true", path.display()));
    }
    let pick = |k: &str, all: &[u32], usual: u32| -> Result<u32, String> {
        let v = num(args, k, 0.0, 1e6)?.map_or(usual, |v| v as u32);
        if all.contains(&v) { Ok(v) } else { Err(format!("`{k}` can be {}", all.iter().map(u32::to_string).collect::<Vec<_>>().join(", "))) }
    };
    let loudness = match get(args, "loudness") {
        None | Some(Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(TARGETS[d.target.min(4)].1),
        Some(Value::String(t)) => Some(TARGETS[one_of("target", t, TARGETS.map(|t| t.0))?].1),
        Some(_) => num(args, "loudness", -60.0, -5.0)?.map(|v| v as f32),
    };
    let word = |k: &str| text(args, k).unwrap_or_default().trim().to_string();
    let mut s = save::Save {
        what, format, loudness,
        range: part(args)?.map(|(a, b)| (a, b.min(d.length()))),
        rate: pick("rate", &save::RATES.map(|r| r.1), 48000)?, bits: pick("bits", &save::BITS.map(|r| r.1), 24)?, kbps: pick("kbps", &save::KBPS.map(|r| r.1), 192)?,
        title: word("title"), by: word("artist"), album: word("album"),
        cover: text(args, "cover").map(there).transpose()?,
        chapters: on(args, "chapters")?.unwrap_or(true),
    };
    if get(args, "track").is_some() {
        let i = track_arg(&d, args)?;
        d = d.alone(i);
        s.what = save::What::Mix;
    }
    later(move |w| {
        let done = save::save(&d, &files, &path, &s, w)?;
        let v = json!({ "saved": done.iter().map(|f| json!({ "file": f.path, "length": r3(f.secs), "loudness_lufs": r2(f.lufs), "peak_dbtp": r2(f.peak) })).collect::<Vec<_>>() });
        Ok(Box::new(move |_| Ok(v)))
    })
}

fn batch(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    let files: Vec<PathBuf> = strings(args, "files")?.iter().map(|f| there(f)).collect::<Result<_, _>>()?;
    let steps: Vec<usize> = strings(args, "steps")?.iter().map(|s| one_of("step", s, deeds::STEPS)).collect::<Result<_, _>>()?;
    if files.is_empty() || steps.is_empty() {
        return Err("give `files` and `steps`".into());
    }
    let out = PathBuf::from(need_str(args, "out")?);
    std::fs::create_dir_all(&out).map_err(|e| format!("can't make {}: {e}", out.display()))?;
    let target = text(args, "target").map_or(Ok(doc(h).target), |t| one_of("target", t, TARGETS.map(|t| t.0)))?;
    let format = text(args, "format").map_or(Ok(0), |f| save::format_named(f).ok_or_else(|| format!("no format \"{f}\": wav, flac, mp3, m4a, ogg, opus")))?;
    let form = save::Save { format, kbps: num(args, "kbps", 96.0, 320.0)?.unwrap_or(192.0) as u32, ..Default::default() };
    later(move |w| {
        let said = deeds::batch_all(&files, &steps, target, &form, &out, w)?;
        Ok(Box::new(move |_| Ok(json!({ "done": said, "folder": out }))))
    })
}

fn library(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    let find = text(args, "search").unwrap_or_default().to_lowercase();
    let has = |t: &[&str]| find.is_empty() || t.iter().any(|t| t.to_lowercase().contains(&find));
    let v = match need_str(args, "what")? {
        "sounds" => json!(synth::ITEMS.iter().filter(|i| has(&[i.name, i.about, i.words])).map(|i| json!({ "name": i.name, "about": i.about, "shelf": match i.shelf { synth::Shelf::Music => "Music", synth::Shelf::Effects => "Effects", synth::Shelf::Ambience => "Ambience", synth::Shelf::Tones => "Tones" }, "seconds": r2(i.secs) })).collect::<Vec<_>>()),
        "effects" => json!(EFFECTS.iter().enumerate().filter(|(k, e)| *k != PLUGIN && has(&[e.name, e.group])).map(|(k, e)| json!({
            "name": e.name, "group": e.group,
            "controls": own_controls(k).into_iter().map(|c| json!({ "name": c.0, "min": c.1, "max": c.2, "start": c.3, "unit": c.4 })).collect::<Vec<_>>(),
            "presets": presets(k).iter().map(|p| p.0).collect::<Vec<_>>(),
        })).collect::<Vec<_>>()),
        "speakers" => json!(speech::speakers().iter().filter(|s| has(&[&s.name, &s.about])).map(|s| json!({ "name": s.name, "about": s.about })).collect::<Vec<_>>()),
        "voices" => json!(h.shelf().voices.iter().filter(|v| has(&[&v.0])).map(|v| json!({ "name": v.0, "voice": voice_json(&v.1) })).collect::<Vec<_>>()),
        "mine" => json!(h.shelf().mine.iter().filter(|p| has(&[p])).map(|p| json!({ "name": Path::new(p).file_stem().map(|s| s.to_string_lossy()), "file": p })).collect::<Vec<_>>()),
        "plugins" => {
            if let Some(f) = text(args, "folder") {
                if !Path::new(f).is_dir() {
                    return Err(format!("no such folder: {f}"));
                }
                let shelf = h.shelf();
                if !shelf.plugin_folders.iter().any(|x| x == f) {
                    shelf.plugin_folders.push(f.into());
                    shelf.save()?;
                }
            }
            if on(args, "look")? == Some(true) || get(args, "folder").is_some() {
                let mut dirs = plugins::folders();
                dirs.extend(h.shelf().plugin_folders.iter().map(PathBuf::from));
                return later(move |w| {
                    let (found, bad) = plugins::look_all(&dirs, w)?;
                    Ok(Box::new(move |h| {
                        let shelf = h.shelf();
                        shelf.plugins = found;
                        shelf.save()?;
                        Ok(json!({ "plugins": plugins_json(shelf), "could_not_open": bad }))
                    }))
                });
            }
            json!({ "plugins": plugins_json(h.shelf()), "folders": plugins::folders() })
        }
        w => return Err(format!("no \"{w}\": sounds, effects, speakers, voices, mine, plugins")),
    };
    Ok(Answer::Now(if v.is_array() { json!({ "found": v }) } else { v }))
}

fn plugins_json(shelf: &SoundShelf) -> Vec<Value> {
    shelf.plugins.iter().map(|p| json!({ "name": p.name, "controls": p.controls.iter().take(40).map(|c| json!({ "name": c.1, "min": c.2, "max": c.3, "start": c.4 })).collect::<Vec<_>>() })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Session, tools};
    use halos_audio::filters::RATE;

    /// Nothing is kept among the user's own files.
    fn dir() -> PathBuf {
        static ONCE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        ONCE.get_or_init(|| {
            let d = std::env::temp_dir().join(format!("halos-agent-sound-{}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            // SAFETY: before anything of these tests reads them.
            unsafe {
                std::env::set_var("HALOS_SOUND_CACHE", d.join("cache"));
                std::env::set_var("HALOS_SOUNDS", d.join("made"));
            }
            d
        })
        .clone()
    }

    fn ok(h: &mut Session, name: &str, args: Value) -> Value {
        tools::call(h, name, &args).unwrap_or_else(|e| panic!("{name} {args}: {e}"))
    }

    fn err(h: &mut Session, name: &str, args: Value) -> String {
        tools::call(h, name, &args).err().unwrap_or_else(|| panic!("{name} {args} should fail"))
    }

    fn near(v: &Value, want: f64, by: f64) {
        assert!(v.as_f64().is_some_and(|v| (v - want).abs() <= by), "{v} is not {want}");
    }

    /// A file of `secs`: what `f` says at each second.
    fn wav(name: &str, secs: f64, f: impl Fn(f64) -> f32) -> String {
        let p = dir().join(format!("{name}.wav"));
        let x: Vec<S> = (0..(secs * RATE as f64) as usize).map(|i| [f(i as f64 / RATE as f64); 2]).collect();
        halos_audio::wav::save(&p, &x, halos_audio::wav::Bits::F32).unwrap();
        p.to_string_lossy().into_owned()
    }

    fn tone(hz: f64, t: f64) -> f32 {
        (t * hz * std::f64::consts::TAU).sin() as f32 * 0.25
    }

    /// Beeps of a second with a silent second after each.
    fn beeps(name: &str, secs: f64) -> String {
        wav(name, secs, |t| if t % 2.0 < 1.0 { tone(440.0, t) } else { 0.0 })
    }

    #[test]
    fn every_sound_tool_explains_itself() {
        let all = list();
        assert!(all.len() >= 20);
        for t in &all {
            assert!(is(t.name), "{}", t.name);
            assert!(t.description.len() > 60, "{}", t.name);
            assert!(t.name == "get_sound_edit" || t.description.contains("E.g."), "{} has no example", t.name);
        }
        assert!(tools::list().iter().any(|t| t.name == "sound_voice"), "they are among the others");
        // Made again and again they are the same texts in memory.
        assert!(std::ptr::eq(list()[3].description, list()[3].description));
        let mut h = Session::default();
        assert!(err(&mut h, "sound_edit", json!({ "action": "cut", "when": 3 })).contains("no `when`"));
        assert!(err(&mut h, "sound_edit", json!({ "action": "delete", "sound": "x" })).contains("sound_add"));
        assert!(err(&mut h, "sound_edit", json!({ "action": "cut", "track": true })).contains("must be text"));
        assert!(err(&mut h, "sound_track", json!({ "action": "add", "mute": "yes" })).contains("true or false"));
        assert!(err(&mut h, "sound_measure", json!({})).contains("empty"));
        assert!(err(&mut h, "sound_play", json!({ "play": true })).contains("launch_app"));
    }

    #[test]
    fn times_are_seconds_however_they_are_written() {
        for (v, want) in [(json!(12.5), 12.5), (json!("12.5s"), 12.5), (json!("1:02.5"), 62.5), (json!("1:00:01"), 3601.0), (json!({ "seconds": 3 }), 3.0)] {
            assert_eq!(seconds(&v), Some(want), "{v}");
        }
        for v in [json!("soon"), json!(-1), json!("1:-2"), json!(null)] {
            assert_eq!(seconds(&v), None, "{v}");
        }
    }

    #[test]
    fn an_agent_cuts_moves_and_undoes() {
        let f = beeps("Talk", 8.0);
        let mut h = Session::default();
        let v = ok(&mut h, "sound_add", json!({ "files": [f] }));
        assert_eq!((v["new_tracks"].as_array().unwrap().len(), v["new_sounds"][0]["name"].as_str()), (1, Some("Talk")), "{v}");
        near(&v["new_sounds"][0]["end"], 8.0, 0.01);
        assert!((h.project.media[0].duration_secs.unwrap() - 8.0).abs() < 0.01);
        // Two seconds out of the middle.
        let v = ok(&mut h, "sound_edit", json!({ "action": "delete_part", "from": 2, "to": "4s" }));
        near(&v["length"], 6.0, 0.01);
        let e = ok(&mut h, "get_sound_edit", json!({}));
        let s = e["tracks"][0]["sounds"].as_array().unwrap().clone();
        assert_eq!(s.len(), 2);
        near(&s[1]["file_from"], 4.0, 1e-3);
        assert!(err(&mut h, "sound_set", json!({ "sound": "Talk", "pitch": 2 })).contains("use an id"), "both are called Talk");
        // Joined again they are one new file, for they don't go on in the same one.
        let v = ok(&mut h, "sound_edit", json!({ "action": "join", "track": "Voice" }));
        assert!(v["done"].as_str().unwrap().contains("Joined"), "{v}");
        assert_eq!(doc(&h).tracks[0].sounds.len(), 1);
        ok(&mut h, "sound_undo", json!({}));
        assert_eq!(doc(&h).tracks[0].sounds.len(), 2);
        // Settings.
        let id = s[1]["id"].clone();
        let v = ok(&mut h, "sound_set", json!({ "sounds": [id], "name": "End", "volume_db": -6, "speed": 50, "fade_out": 1, "shape": "Sharp", "keep": "music" }));
        near(&v["sounds"][0]["end"], 2.0 + 8.0, 0.01);
        assert_eq!((v["sounds"][0]["keep"].as_str(), v["sounds"][0]["shape"].as_str()), (Some("Music"), Some("Sharp")));
        // Trimming stops where the file does.
        let v = ok(&mut h, "sound_set", json!({ "sound": "end", "trim_end": 100 }));
        near(&v["sounds"][0]["end"], 10.0, 0.01);
        ok(&mut h, "sound_set", json!({ "sound": "End", "lock": true }));
        assert!(err(&mut h, "sound_edit", json!({ "action": "delete", "sound": "End" })).contains("locked"));
        ok(&mut h, "sound_set", json!({ "sound": "End", "lock": false }));
        ok(&mut h, "sound_edit", json!({ "action": "move", "sound": "End", "by": 1.5 }));
        near(&json!(doc(&h).tracks[0].sounds[1].start), 3.5, 1e-6);
        assert!(err(&mut h, "sound_edit", json!({ "action": "move", "sound": "End", "down": 5 })).contains("no room"));
        let v = ok(&mut h, "sound_edit", json!({ "action": "copy", "sound": "End", "at": 20 }));
        near(&v["new_sounds"][0]["start"], 20.0, 1e-6);
        ok(&mut h, "sound_edit", json!({ "action": "cut", "at": 21 }));
        assert_eq!(doc(&h).tracks[0].sounds.len(), 4);
        // All the way back, and forth again.
        let steps = ok(&mut h, "get_sound_edit", json!({}))["steps"]["names"].as_array().unwrap().len();
        assert!(steps > 8);
        assert_eq!(ok(&mut h, "sound_undo", json!({ "to": 1 }))["now_at_step"], 1);
        assert!(doc(&h).is_empty());
        assert!(err(&mut h, "sound_undo", json!({})).contains("Nothing"));
        ok(&mut h, "sound_undo", json!({ "to": steps }));
        assert_eq!(doc(&h).tracks[0].sounds.len(), 4);
        assert!(h.dirty());
    }

    #[test]
    fn an_agent_gives_a_recording_another_voice() {
        let mut h = Session::default();
        assert!(err(&mut h, "sound_change_voice", json!({ "voice": "Maya" })).contains("no voice track"));
        ok(&mut h, "sound_add", json!({ "files": [beeps("Actor", 4.0)] }));
        ok(&mut h, "sound_track", json!({ "track": 1, "name": "Actor", "kind": "Voice" }));
        let e = err(&mut h, "sound_change_voice", json!({ "voice": "Nobody" }));
        assert!(e.contains("Maya") && e.contains("Atlas"), "{e}");
        assert!(err(&mut h, "sound_change_voice", json!({ "voice": "maya", "pitch": 40 })).contains("12"));
        if !halos_voice::installed() {
            // Nothing is downloaded before the user said yes.
            let e = err(&mut h, "sound_change_voice", json!({ "voice": "maya" }));
            assert!(e.contains("MB") && e.contains("download:true"), "{e}");
        }
        ok(&mut h, "sound_track", json!({ "track": "Actor", "lock": true }));
        assert!(err(&mut h, "sound_change_voice", json!({ "voice": "maya" })).contains("locked"));
        assert!(h.project.sound.tracks[0].sounds[0].takes.is_empty());
    }

    fn heard(file: &str) -> Vec<String> {
        let mut h = Session::default();
        ok(&mut h, "sound_add", json!({ "files": [file] }));
        let id = h.project.sound.tracks[0].sounds[0].id.0.to_string();
        ok(&mut h, "sound_text", json!({ "action": "hear", "sounds": [id] }));
        h.project.sound.words[0].words.iter().map(|w| w.text.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric()).to_string()).filter(|w| !w.is_empty()).collect()
    }

    /// With the real model: `HALOS_VOICE`, `HALOS_LIGHTING` (its folders), `HALOS_TEST_SPEECH`
    /// (a recording of somebody) and `HALOS_TEST_PROGRAM` (halos-mcp.exe).
    #[test]
    #[ignore]
    fn an_agent_gives_a_recording_another_voice_with_the_real_model() {
        let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} is not set"));
        let _ = halos_encore::PROGRAM.set(var("HALOS_TEST_PROGRAM").into());
        dir();
        let mut h = Session::default();
        ok(&mut h, "sound_add", json!({ "files": [var("HALOS_TEST_SPEECH")] }));
        ok(&mut h, "sound_track", json!({ "track": 1, "name": "Actor", "kind": "Voice" }));
        let was = ok(&mut h, "sound_measure", json!({ "problems": false }));
        for who in ["Atlas", "Maya"] {
            let t = std::time::Instant::now();
            let v = ok(&mut h, "sound_change_voice", json!({ "voice": who }));
            println!("{v} in {:.1} s", t.elapsed().as_secs_f32());
            assert_eq!(halos_encore::active(), None, "the model is closed again");
            let now = ok(&mut h, "sound_measure", json!({ "problems": false }));
            println!("{} LUFS, was {}", now["loudness_lufs"], was["loudness_lufs"]);
            near(&now["loudness_lufs"], was["loudness_lufs"].as_f64().unwrap(), 3.0);
            // It is understood about as well as the recording.
            let t = h.project.sound.tracks[0].sounds[0].takes.last().unwrap().media;
            let (old, new) = (heard(&var("HALOS_TEST_SPEECH")), heard(&h.project.media(t).unwrap().path.clone()));
            let same = old.iter().filter(|w| new.contains(w)).count() as f64 / old.len().max(1) as f64;
            println!("{:.0}% of the {} words are heard again\n{}\n{}", same * 100.0, old.len(), old.join(" "), new.join(" "));
        }
        let s = h.project.sound.tracks[0].sounds[0].clone();
        assert_eq!(s.takes.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Take 1", "As Atlas", "As Maya"]);
        // Told to stop in the middle, it stops, and the model is closed with it.
        let Answer::Later(job) = begin(&mut h, "sound_change_voice", &json!({ "voice": "Leo" })).unwrap() else { panic!("not at once") };
        let w = Work::default();
        let (stop, t) = (w.clone(), std::time::Instant::now());
        std::thread::spawn(move || {
            while stop.progress.get() < 0.1 && t.elapsed().as_secs() < 30 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            stop.stop();
        });
        assert_eq!((job.run)(&w).err().as_deref(), Some("Stopped"));
        assert_eq!((halos_encore::active(), h.project.sound.tracks[0].sounds[0].takes.len()), (None, 3));
        ok(&mut h, "sound_takes", json!({ "action": "use", "sound": s.name, "take": 1 }));
        ok(&mut h, "sound_undo", json!({}));
    }

    #[test]
    fn an_agent_mixes_tracks_effects_and_lines() {
        let mut h = Session::default();
        ok(&mut h, "sound_add", json!({ "files": [beeps("Voice", 6.0)] }));
        ok(&mut h, "sound_track", json!({ "track": 1, "name": "Host", "kind": "Voice" }));
        let v = ok(&mut h, "sound_track", json!({ "action": "add", "name": "Music", "kind": "Music", "volume_db": -8, "pan": -20, "sends": { "Reverb": 25 }, "quick": { "Duck": 60 } }));
        assert_eq!((v["sends"]["Reverb"].as_f64(), v["quick"]["Duck"].as_f64()), (Some(25.0), Some(60.0)), "{v}");
        let v = ok(&mut h, "sound_add", json!({ "describe": "rain for 8 seconds", "track": "Music" }));
        near(&v["new_sounds"][0]["end"], 8.0, 0.1);
        // The voice, the easy way.
        let v = ok(&mut h, "sound_voice", json!({ "fix": true }));
        assert_eq!((v["voices"][0]["track"].as_str(), v["voices"][0]["voice"]["quality"].as_str()), (Some("Host"), Some("Studio")));
        let v = ok(&mut h, "sound_voice", json!({ "track": "Host", "noise": "Light", "remove": ["Hiss", "harsh s"], "sounds_like": "narrator", "clarity": 80 }));
        let x = &v["voices"][0]["voice"];
        assert_eq!((x["noise"].as_f64(), x["remove"].clone(), x["sounds_like"].as_str(), x["pitch"].as_f64()), (Some(35.0), json!(["Hiss", "Harsh S"]), Some("Narrator"), Some(-1.0)));
        ok(&mut h, "sound_voice", json!({ "save_as": "My Podcast" }));
        ok(&mut h, "sound_voice", json!({ "reset": true }));
        assert!(!doc(&h).tracks[0].voice.changed());
        ok(&mut h, "sound_voice", json!({ "use": "my podcast" }));
        assert_eq!(doc(&h).tracks[0].voice.clarity, 80.0);
        assert!(err(&mut h, "sound_voice", json!({ "track": "Music", "fix": true })).contains("only voice tracks"));
        // Effects by name.
        let v = ok(&mut h, "sound_effect", json!({ "on": "Host", "effect": "compressor", "preset": "Podcast", "params": { "Ratio": 5 } }));
        assert_eq!((v["effects"][0]["params"]["Threshold"].as_f64(), v["effects"][0]["params"]["Ratio"].as_f64()), (Some(-22.0), Some(5.0)));
        ok(&mut h, "sound_effect", json!({ "on": "Host", "effect": "Equalizer", "params": { "Mid": 900, "Mid Gain": -4 }, "to": 1 }));
        assert_eq!(doc(&h).tracks[0].effects[0].values[4..6], [900.0, -4.0]);
        assert!(err(&mut h, "sound_effect", json!({ "on": "Host", "action": "set", "effect": "Compressor", "params": { "Ratio": 99 } })).contains("from 1 to 20"));
        assert!(err(&mut h, "sound_effect", json!({ "on": "Host", "effect": "Flanger 9" })).contains("sound_library"));
        ok(&mut h, "sound_effect", json!({ "on": "master", "action": "set", "effect": "Limiter", "params": { "Ceiling": -2 } }));
        ok(&mut h, "sound_effect", json!({ "on": "bus:Reverb", "action": "set", "effect": "1", "preset": "Church" }));
        assert!(ok(&mut h, "sound_effect", json!({ "on": "Host", "effect": "Match Tone" }))["note"].is_string());
        // Lines.
        ok(&mut h, "sound_line", json!({ "track": "Music", "what": "volume", "points": [[0, 0], ["2s", -12], [4, 0]] }));
        ok(&mut h, "sound_line", json!({ "track": "Host", "what": "Compressor:Threshold", "points": [[1, -30]] }));
        let v = ok(&mut h, "sound_line", json!({ "track": "Music", "what": "volume", "points": [[1, -3], [3, -3]] }));
        assert_eq!(v["points"], json!([[0.0, 0.0], [1.0, -3.0], [3.0, -3.0], [4.0, 0.0]]), "what is between them goes");
        assert!(err(&mut h, "sound_line", json!({ "track": "Host", "what": "pan", "points": [[1, 300]] })).contains("-100"));
        // A removed effect takes its line along.
        ok(&mut h, "sound_effect", json!({ "on": "Host", "action": "remove", "effect": "Compressor" }));
        assert!(doc(&h).tracks[0].lines.is_empty());
        // The whole.
        let v = ok(&mut h, "sound_mix", json!({ "target": "Podcast", "tempo": 96, "key": "F# Minor", "bus": { "add": "Echo", "name": "Far", "volume_db": -4 }, "mix": "B" }));
        assert_eq!((v["key"].as_str(), v["mix"].as_str(), v["buses"][2]["name"].as_str()), (Some("F# Minor"), Some("B"), Some("Far")), "{v}");
        ok(&mut h, "sound_track", json!({ "action": "group", "track": "Host", "name": "People" }));
        let e = ok(&mut h, "get_sound_edit", json!({}));
        assert_eq!((e["tracks"][0]["kind"].as_str(), e["tracks"][1]["into"].as_str()), (Some("Group"), Some("People")));
        ok(&mut h, "sound_track", json!({ "action": "move", "track": "Music", "to": 1 }));
        assert_eq!(doc(&h).tracks[0].name, "Music");
        ok(&mut h, "sound_track", json!({ "action": "remove", "track": "People" }));
        assert!(doc(&h).tracks.iter().all(|t| t.into.is_none()));
        assert_eq!(ok(&mut h, "sound_do", json!({ "job": "duck" }))["tracks_that_go_quiet_under_voices"], 1);
    }

    #[test]
    fn an_agent_measures_looks_and_saves() {
        if !halos_media::ffmpeg::available() {
            return;
        }
        let mut h = Session::default();
        ok(&mut h, "sound_add", json!({ "files": [wav("Steady", 6.0, |t| tone(1000.0, t))], "track": null }));
        ok(&mut h, "sound_mix", json!({ "target": "Podcast" }));
        let v = ok(&mut h, "sound_measure", json!({ "step": 2 }));
        // A sine on both sides: its loudness is its peak level, within a bit of the weighting.
        near(&v["loudness_lufs"], -12.0, 1.0);
        near(&v["peak_dbtp"], -12.0, 0.3);
        near(&v["target"]["lufs"], -16.0, 0.0);
        assert!(v["problems"].is_array());
        // Matched to its target, it is there.
        ok(&mut h, "sound_do", json!({ "job": "match_loudness" }));
        near(&ok(&mut h, "sound_measure", json!({ "problems": false }))["loudness_lufs"], -16.0, 0.6);
        // The picture shows the tone in its row.
        let v = ok(&mut h, "sound_look", json!({ "sound": "Steady", "from": 1, "to": 3, "width": 200, "height": 100 }));
        assert!(v["png"].as_str().unwrap().starts_with("iVBORw0KGgo"));
        near(&v["hz_from_top"][10], 40.0, 1.0);
        assert!(ok(&mut h, "sound_look", json!({ "width": 200, "height": 100 }))["png"].is_string(), "the mix too");
        // Saved as loud as it was asked for.
        let out = dir().join("Out.mp3");
        let v = ok(&mut h, "sound_save", json!({ "path": out, "loudness": "Online video", "title": "One" }));
        near(&v["saved"][0]["loudness_lufs"], -14.0, 0.5);
        assert!(out.is_file());
        assert!(err(&mut h, "sound_save", json!({ "path": out })).contains("overwrite"));
        assert!(err(&mut h, "sound_save", json!({ "path": "C:/x.doc" })).contains(".wav"));
        assert!(err(&mut h, "sound_save", json!({ "path": dir().join("a.wav"), "rate": 8000 })).contains("44100"));
        // Onto the video edit, and its sound back again.
        let v = ok(&mut h, "sound_save", json!({ "to_video": true }));
        assert_eq!(v["on_track"], "Audio Edit");
        let i = h.project.edit_index().unwrap();
        let t = h.project.sequences[i].tracks.iter().find(|t| t.name == "Audio Edit").unwrap();
        assert_eq!(t.clips.len(), 1);
        let v = ok(&mut h, "sound_add", json!({ "from_video": true }));
        assert_eq!(v["new_tracks"], json!(["Audio Edit (video)"]), "{v}");
        // Many files.
        let v = ok(&mut h, "sound_batch", json!({ "files": [beeps("B1", 4.0), beeps("B2", 4.0)], "steps": ["Remove Silence", "Another Format"], "format": "flac", "out": dir().join("batch") }));
        assert!(v["done"].as_str().unwrap().starts_with("2 of 2"), "{v}");
    }

    #[test]
    fn an_agent_repairs_and_uses_takes_and_notes() {
        let mut h = Session::default();
        // A tone with a whistle in it for a while.
        ok(&mut h, "sound_add", json!({ "files": [wav("Whistle", 5.0, |t| tone(300.0, t) + if (2.0..2.5).contains(&t) { tone(3000.0, t) } else { 0.0 })] }));
        let v = ok(&mut h, "sound_repair", json!({ "sound": "Whistle", "areas": [{ "from": 1.95, "to": 2.55, "low": 2700, "high": 3300 }], "how": "take_out" }));
        assert_eq!((v["repaired"].as_u64(), v["new_track"].as_str()), (Some(1), Some("Taken Out")));
        assert_eq!(ok(&mut h, "get_sound_edit", json!({}))["tracks"][0]["sounds"][0]["repairs"], 1);
        assert!(err(&mut h, "sound_repair", json!({ "sound": "Whistle", "areas": [{ "from": 9, "to": 10 }] })).contains("plays from"));
        ok(&mut h, "sound_repair", json!({ "sound": "Whistle", "undo": true }));
        assert!(doc(&h).tracks[0].sounds[0].mends.is_empty());
        // Takes.
        let second = wav("Second", 5.0, |t| tone(400.0, t));
        let v = ok(&mut h, "sound_takes", json!({ "action": "add", "sound": "Whistle", "file": second }));
        assert_eq!(v["takes"]["names"], json!(["Take 1", "Take 2"]));
        let v = ok(&mut h, "sound_takes", json!({ "action": "use", "sound": "Whistle", "take": 1, "from": 0, "to": 2 }));
        assert_eq!(v["takes"]["heard"].as_array().unwrap().iter().map(|p| p["take"].as_u64().unwrap()).collect::<Vec<_>>(), [1, 2], "{v}");
        near(&v["takes"]["heard"][0]["to"], 2.0, 0.01);
        assert!(err(&mut h, "sound_takes", json!({ "action": "use", "sound": "Whistle", "take": 5 })).contains("1 to 2"));
        ok(&mut h, "sound_takes", json!({ "action": "remove", "sound": "Whistle", "take": 2 }));
        // Three notes, one of them between two keys.
        let sung = wav("Sung", 3.0, |t| { let hz = [220.0, 252.0, 277.18][(t as usize).min(2)]; (1..6).map(|k| tone(hz * k as f64, t) / k as f32).sum::<f32>() * ((t % 1.0) * 20.0).min(1.0).min((1.0 - t % 1.0) * 20.0) as f32 });
        ok(&mut h, "sound_add", json!({ "files": [sung] }));
        ok(&mut h, "sound_mix", json!({ "key": "A Major" }));
        let v = ok(&mut h, "sound_notes", json!({ "action": "tune", "sound": "Sung", "strength": 100 }));
        let to: Vec<f64> = v["notes"].as_array().unwrap().iter().map(|n| n["to"].as_f64().unwrap()).collect();
        assert_eq!(to, [57.0, 59.0, 61.0], "{v}");
        let v = ok(&mut h, "sound_notes", json!({ "action": "set", "sound": "Sung", "notes": [{ "note": 1, "by": 2 }], "steady": 40 }));
        assert_eq!((v["notes"][0]["to"].as_f64(), v["steady"].as_f64()), (Some(59.0), Some(40.0)));
        ok(&mut h, "sound_notes", json!({ "action": "clear", "sound": "Sung" }));
        // Silence goes.
        ok(&mut h, "sound_add", json!({ "files": [beeps("Beeps", 8.0)] }));
        let v = ok(&mut h, "sound_do", json!({ "job": "remove_silence", "sound": "Beeps", "below_db": -50, "longer": 0.5, "keep": 0.2 }));
        assert!(v["done"].is_string(), "{v}");
        let left: f64 = doc(&h).tracks.iter().flat_map(|t| &t.sounds).filter(|s| s.name == "Beeps").map(|s| s.len).sum();
        near(&json!(left), 4.0 + 3.0 * 0.4 + 0.2, 0.05);
        // Markers.
        ok(&mut h, "sound_mark", json!({ "action": "add", "kind": "chapter", "at": 0, "name": "Hello" }));
        ok(&mut h, "sound_mark", json!({ "action": "add", "kind": "region", "at": 2, "len": 1.5 }));
        ok(&mut h, "sound_mark", json!({ "action": "set", "mark": 2, "name": "Good", "at": 3 }));
        let f = dir().join("marks.txt");
        ok(&mut h, "sound_mark", json!({ "action": "write_file", "path": f }));
        ok(&mut h, "sound_mark", json!({ "action": "clear" }));
        let v = ok(&mut h, "sound_mark", json!({ "action": "read_file", "path": f }));
        assert_eq!(v["marks"].as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Hello", "Good"], "{v}");
    }

    #[test]
    fn an_agent_edits_speech_as_text() {
        dir();
        let mut h = Session::default();
        if ok(&mut h, "sound_library", json!({ "what": "speakers" }))["found"].as_array().is_none_or(Vec::is_empty) {
            return;
        }
        let v = ok(&mut h, "sound_add", json!({ "speak": "Good morning, um, everybody. The red house is on the hill.", "at": 1 }));
        near(&v["new_sounds"][0]["start"], 1.0, 1e-6);
        let v = ok(&mut h, "sound_text", json!({ "action": "read" }));
        let all: String = v["lines"].as_array().unwrap().iter().map(|l| l["text"].as_str().unwrap()).collect::<Vec<_>>().join(" ");
        assert!(all.contains("red house"), "{v}");
        assert_eq!(v["counts"]["um"]["found"], 1, "{v}");
        let long = doc(&h).length();
        ok(&mut h, "sound_text", json!({ "action": "cut", "kind": "um" }));
        ok(&mut h, "sound_text", json!({ "action": "cut", "find": "the red" }));
        assert!(doc(&h).length() < long - 0.3);
        let v = ok(&mut h, "sound_text", json!({ "action": "read" }));
        assert!(v["lines"].to_string().contains("\"cut\""), "{v}");
        assert!(err(&mut h, "sound_text", json!({ "action": "cut", "find": "blue whale" })).contains("nobody says"));
        ok(&mut h, "sound_text", json!({ "action": "restore", "find": "the red" }));
        // In the same voice.
        let v = ok(&mut h, "sound_text", json!({ "action": "say_instead", "find": "hill", "text": "mountain" }));
        assert!(v["done"].is_string(), "{v}");
        ok(&mut h, "sound_text", json!({ "action": "speaker", "find": "Good morning", "who": "Ann" }));
        ok(&mut h, "sound_text", json!({ "action": "rename", "who": "Ann", "name": "Anna" }));
        assert!(doc(&h).people.contains(&"Anna".to_string()));
        let f = dir().join("said.srt");
        ok(&mut h, "sound_text", json!({ "action": "export", "path": f }));
        assert!(std::fs::read_to_string(f).unwrap().contains("-->"));
        assert!(ok(&mut h, "sound_text", json!({ "action": "captions" }))["captions"].as_u64().unwrap() > 0);
    }

    #[test]
    fn the_library_lists_everything() {
        let mut h = Session::default();
        for (what, least) in [("sounds", 40), ("effects", 45)] {
            let v = ok(&mut h, "sound_library", json!({ "what": what }));
            assert!(v["found"].as_array().unwrap().len() >= least, "{what}");
        }
        let v = ok(&mut h, "sound_library", json!({ "what": "effects", "search": "equalizer" }));
        let eq = &v["found"][0];
        assert_eq!((eq["controls"][0]["name"].as_str(), eq["controls"][1]["name"].as_str()), (Some("Low"), Some("Low Gain")));
        // Every effect in the list can be added by its name, with every control and preset.
        ok(&mut h, "sound_track", json!({ "action": "add", "name": "T" }));
        for e in ok(&mut h, "sound_library", json!({ "what": "effects" }))["found"].as_array().unwrap() {
            let params: Map<String, Value> = e["controls"].as_array().unwrap().iter().map(|c| (c["name"].as_str().unwrap().into(), c["max"].clone())).collect();
            assert_eq!(params.len(), e["controls"].as_array().unwrap().len(), "two controls of {} have one name", e["name"]);
            ok(&mut h, "sound_effect", json!({ "on": "T", "effect": e["name"], "params": params }));
            for p in e["presets"].as_array().unwrap() {
                ok(&mut h, "sound_effect", json!({ "on": "T", "action": "set", "effect": e["name"], "preset": p }));
            }
        }
        assert!(ok(&mut h, "sound_library", json!({ "what": "plugins" }))["plugins"].is_array());
    }
}
