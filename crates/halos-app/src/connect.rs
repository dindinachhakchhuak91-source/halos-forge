//! MCP (in the top menu): a window that lets AI apps (Claude, Codex, Cursor, Gemini...) use Halos
//! through `halos-mcp`, which is installed beside the app. Apps that keep their servers in
//! a JSON file are connected with a click; the ones with a command of their own for it get
//! that command to paste.

use std::path::{Path, PathBuf};

use egui::{Color32, RichText, vec2};
use egui_phosphor::regular as icon;
use serde_json::{Map, Value, json};

use crate::theme;

/// What Halos is called in the settings of AI apps.
const NAME: &str = "halos";

#[derive(Clone, Copy, PartialEq, Debug)]
enum App {
    Claude,
    ClaudeCode,
    Codex,
    Cursor,
    Gemini,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    /// The app isn't on this computer.
    Missing,
    Off,
    On,
}

/// Where AI apps keep their settings.
struct Folders {
    home: PathBuf,
    roaming: PathBuf,
    local: PathBuf,
}

impl Folders {
    fn here() -> Folders {
        let v = |k: &str| std::env::var_os(k).map(PathBuf::from).unwrap_or_default();
        Folders { home: v("USERPROFILE"), roaming: v("APPDATA"), local: v("LOCALAPPDATA") }
    }
}

impl App {
    const ALL: [App; 5] = [App::Claude, App::ClaudeCode, App::Codex, App::Cursor, App::Gemini];

    fn name(self) -> &'static str {
        match self {
            App::Claude => "Claude",
            App::ClaudeCode => "Claude Code",
            App::Codex => "Codex",
            App::Cursor => "Cursor",
            App::Gemini => "Gemini CLI",
        }
    }

    /// The files with this app's servers, in the folders of it that exist.
    fn files(self, f: &Folders) -> Vec<PathBuf> {
        let one = |dir: PathBuf, file: &str| if dir.is_dir() { vec![dir.join(file)] } else { Vec::new() };
        match self {
            App::Claude => {
                // From Microsoft's store format it has a folder of its own for this.
                let packed = std::fs::read_dir(f.local.join("Packages")).into_iter().flatten().flatten();
                let packed = packed.filter(|e| e.file_name().to_string_lossy().starts_with("Claude_")).map(|e| e.path().join("LocalCache").join("Roaming").join("Claude"));
                packed.chain([f.roaming.join("Claude")]).flat_map(|d| one(d, "claude_desktop_config.json")).collect()
            }
            App::ClaudeCode => if f.home.join(".claude").is_dir() { vec![f.home.join(".claude.json")] } else { Vec::new() },
            App::Codex => one(f.home.join(".codex"), "config.toml"),
            App::Cursor => one(f.home.join(".cursor"), "mcp.json"),
            App::Gemini => one(f.home.join(".gemini"), "settings.json"),
        }
    }

    /// The command that connects it, for the apps that have one.
    fn command(self, server: &Path) -> Option<String> {
        match self {
            App::ClaudeCode => Some(format!("claude mcp add --scope user {NAME} -- \"{}\"", server.display())),
            App::Codex => Some(format!("codex mcp add {NAME} -- \"{}\"", server.display())),
            _ => None,
        }
    }

    fn state(self, f: &Folders, server: &Path) -> State {
        let files = self.files(f);
        let on = |p: &PathBuf| {
            let text = std::fs::read_to_string(p).unwrap_or_default();
            if self == App::Codex {
                // TOML, where the path is in either kind of quotes.
                let path = server.display().to_string();
                return text.contains(&format!("[mcp_servers.{NAME}]")) && (text.contains(&path) || text.contains(&path.replace('\\', "\\\\")));
            }
            let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
            v["mcpServers"][NAME]["command"].as_str().is_some_and(|c| Path::new(c) == server)
        };
        match files.is_empty() {
            true => State::Missing,
            false if files.iter().all(on) => State::On,
            false => State::Off,
        }
    }
}

/// `text` (an app's settings) with Halos among its servers, or without it. Everything else
/// stays as it is.
fn changed(text: &str, server: Option<&Path>) -> Result<String, String> {
    let text = text.trim_start_matches('\u{feff}');
    let mut v: Value = if text.trim().is_empty() { json!({}) } else { serde_json::from_str(text).map_err(|_| "its settings can't be read")? };
    let all = v.as_object_mut().ok_or("its settings can't be read")?;
    let servers = all.entry("mcpServers").or_insert_with(|| Value::Object(Map::new())).as_object_mut().ok_or("its settings can't be read")?;
    match server {
        Some(p) => {
            servers.insert(NAME.into(), entry(p));
        }
        None => {
            servers.shift_remove(NAME);
        }
    }
    serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
}

fn entry(server: &Path) -> Value {
    json!({ "command": server.to_string_lossy() })
}

/// Connects (or, without `server`, disconnects) an app through its settings files. Each is
/// copied to `….halos-backup` first.
fn write(files: &[PathBuf], server: Option<&Path>) -> Result<(), String> {
    for p in files {
        let old = match std::fs::read_to_string(p) {
            Ok(t) => Some(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        let new = changed(old.as_deref().unwrap_or_default(), server)?;
        let beside = |end: &str| PathBuf::from(format!("{}.{end}", p.display()));
        if let Some(t) = &old {
            std::fs::write(beside("halos-backup"), t).map_err(|e| e.to_string())?;
        }
        // Whole or not at all.
        std::fs::write(beside("halos-new"), new).and_then(|()| std::fs::rename(beside("halos-new"), p)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(Default)]
pub struct ConnectWindow {
    open: bool,
    states: Vec<(App, State)>,
    notice: String,
    focused: bool,
}

/// `halos-mcp`, beside the app.
fn server() -> Option<PathBuf> {
    let p = std::env::current_exe().ok()?.with_file_name(if cfg!(windows) { "halos-mcp.exe" } else { "halos-mcp" });
    p.is_file().then_some(p)
}

impl ConnectWindow {
    pub fn open(&mut self) {
        self.open = true;
        self.notice.clear();
        self.look();
    }

    /// Reads the apps' settings: when the window opens or is returned to, not every frame.
    fn look(&mut self) {
        let (f, s) = (Folders::here(), server().unwrap_or_default());
        self.states = App::ALL.map(|a| (a, a.state(&f, &s))).to_vec();
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let builder = egui::ViewportBuilder::default().with_title("MCP — Halos Forge").with_inner_size([500.0, 452.0]).with_resizable(false).with_icon(theme::app_icon_cached());
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("halos_connect"), builder, |ui, _class| {
            let (close, focused) = ui.input(|i| (i.viewport().close_requested() || i.key_pressed(egui::Key::Escape), i.focused));
            if close {
                self.open = false;
            }
            // Back from a terminal, say: the command may have been run.
            if focused && !self.focused {
                self.look();
            }
            self.focused = focused;
            egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::symmetric(20, 16))).show(ui, |ui| self.contents(ui));
        });
    }

    pub(crate) fn contents(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.label(RichText::new("MCP").size(18.0).strong());
        ui.label(RichText::new("Connect an AI app, then ask it to edit the project you have open. You can undo its edits.").color(theme::TEXT_DIM));
        ui.add_space(6.0);
        let Some(server) = server() else {
            ui.label("The AI connector (halos-mcp) is missing. Install Halos Forge again to get it.");
            return;
        };
        let mut look = false;
        for (app, state) in self.states.clone() {
            let about = match (state, app.command(&server)) {
                (State::Missing, _) => "Not found on this computer",
                (State::On, _) => "Connected",
                (State::Off, Some(_)) => "Copy the command and run it in a terminal",
                (State::Off, None) => "Not connected",
            };
            row(ui, app.name(), about, state == State::On, |ui| match (state, app.command(&server)) {
                (State::Missing, _) | (State::On, Some(_)) => {}
                (State::Off, Some(c)) => {
                    if button(ui, "Copy Command", false) {
                        ui.ctx().copy_text(c);
                        self.notice = format!("Copied. Run it in a terminal, then restart {}.", app.name());
                    }
                }
                (_, None) => {
                    let on = state == State::Off;
                    if button(ui, if on { "Connect" } else { "Disconnect" }, on) {
                        self.notice = match write(&app.files(&Folders::here()), on.then_some(server.as_path())) {
                            Ok(()) => format!("{}. Close {} completely and open it again.", if on { "Connected" } else { "Disconnected" }, app.name()),
                            Err(e) => format!("Couldn't change {}: {e}. Use Copy Settings instead.", app.name()),
                        };
                        look = true;
                    }
                }
            });
        }
        row(ui, "Another app", "Any app that can use MCP servers", false, |ui| {
            if button(ui, "Copy Settings", false) {
                ui.ctx().copy_text(serde_json::to_string_pretty(&json!({ "mcpServers": { NAME: entry(&server) } })).unwrap_or_default());
                self.notice = "Copied. Paste it in the app's MCP settings.".into();
            }
        });
        if look {
            self.look();
        }
        ui.add_space(4.0);
        if self.notice.is_empty() {
            ui.label(RichText::new("What the AI looks at in your project is sent to the company that runs it.").size(12.0).color(theme::TEXT_DIM));
        } else {
            ui.label(RichText::new(&self.notice).size(12.0).color(theme::TEXT));
        }
    }
}

pub(crate) fn button(ui: &mut egui::Ui, text: &str, main: bool) -> bool {
    let (ink, fill) = if main { (Color32::WHITE, theme::ACCENT) } else { (theme::TEXT, theme::WIDGET_HOVER) };
    ui.add(egui::Button::new(RichText::new(text).color(ink)).fill(fill).min_size(vec2(112.0, 28.0))).clicked()
}

pub(crate) fn row(ui: &mut egui::Ui, name: &str, about: &str, on: bool, end: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(theme::WIDGET).corner_radius(6).inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_height(34.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(RichText::new(name).strong());
                let about = if on { RichText::new(format!("{}  {about}", icon::CHECK)).color(theme::GOOD) } else { RichText::new(about).color(theme::TEXT_DIM) };
                ui.label(about.size(12.0));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), end);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_are_connected_and_the_rest_of_their_settings_stays() {
        let dir = halos_scratch::dir().join(format!("halos-connect-{}", std::process::id()));
        let f = Folders { home: dir.join("home"), roaming: dir.join("roaming"), local: dir.join("local") };
        let exe = Path::new(r"C:\Apps\Halos Forge\halos-mcp.exe");
        assert!(App::ALL.iter().all(|a| a.state(&f, exe) == State::Missing));
        // The store's Claude and the plain one are both connected.
        let packed = f.local.join(r"Packages\Claude_abc\LocalCache\Roaming\Claude");
        for d in [&packed, &f.roaming.join("Claude"), &f.home.join(".cursor"), &f.home.join(".codex"), &f.home.join(".claude")] {
            std::fs::create_dir_all(d).unwrap();
        }
        let old = r#"{"zoom":1,"mcpServers":{"other":{"command":"x","args":["1"]}},"alpha":true}"#;
        let file = packed.join("claude_desktop_config.json");
        std::fs::write(&file, old).unwrap();
        assert_eq!(App::Claude.state(&f, exe), State::Off);
        write(&App::Claude.files(&f), Some(exe)).unwrap();
        assert_eq!((App::Claude.files(&f).len(), App::Claude.state(&f, exe)), (2, State::On));
        let now = std::fs::read_to_string(&file).unwrap();
        let v: Value = serde_json::from_str(&now).unwrap();
        assert_eq!((v["mcpServers"]["other"]["args"][0].clone(), v["mcpServers"][NAME]["command"].clone()), (json!("1"), json!(exe.to_str())));
        assert!(now.find("zoom") < now.find("mcpServers") && now.find("mcpServers") < now.find("alpha"), "in the same order");
        // Another copy of Halos isn't this one.
        assert_eq!(App::Claude.state(&f, Path::new("D:/halos-mcp.exe")), State::Off);
        write(&App::Claude.files(&f), None).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v, serde_json::from_str::<Value>(old).unwrap());
        // Settings that can't be read are left alone.
        let cursor = f.home.join(".cursor").join("mcp.json");
        std::fs::write(&cursor, "{ // mine\n}").unwrap();
        assert!(write(&App::Cursor.files(&f), Some(exe)).is_err());
        assert_eq!(std::fs::read_to_string(&cursor).unwrap(), "{ // mine\n}");
        // Those with a command are only looked at.
        std::fs::write(f.home.join(".codex/config.toml"), "[mcp_servers.halos]\ncommand = \"C:\\\\Apps\\\\Halos Forge\\\\halos-mcp.exe\"\n").unwrap();
        assert_eq!((App::Codex.state(&f, exe), App::ClaudeCode.state(&f, exe)), (State::On, State::Off));
        std::fs::remove_dir_all(dir).ok();
    }
}
