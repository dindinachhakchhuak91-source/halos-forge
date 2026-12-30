//! Fonts titles can use: the system's font files, found by family name.
//!
//! A title's `font` is a family name from [`FAMILIES`] (any case), or the path of a
//! `.ttf`/`.otf` file. Files are only looked up here; the app loads a face the first
//! time a title draws with it.

use std::path::{Path, PathBuf};

/// A font family and its files: regular, bold, italic, bold italic. An empty name
/// means the family has no such face (the nearest one is used).
pub struct Family {
    pub name: &'static str,
    pub files: [&'static str; 4],
}

const fn fam(name: &'static str, files: [&'static str; 4]) -> Family {
    Family { name, files }
}

/// Families Halos knows by name (those whose files are installed are offered).
pub const FAMILIES: &[Family] = &[
    fam("Segoe UI", ["segoeui.ttf", "segoeuib.ttf", "segoeuii.ttf", "segoeuiz.ttf"]),
    fam("Segoe UI Light", ["segoeuil.ttf", "", "seguili.ttf", ""]),
    fam("Segoe UI Semibold", ["seguisb.ttf", "", "seguisbi.ttf", ""]),
    fam("Segoe UI Black", ["seguibl.ttf", "", "seguibli.ttf", ""]),
    fam("Bahnschrift", ["bahnschrift.ttf", "", "", ""]),
    fam("Arial", ["arial.ttf", "arialbd.ttf", "ariali.ttf", "arialbi.ttf"]),
    fam("Arial Black", ["ariblk.ttf", "", "", ""]),
    fam("Arial Narrow", ["ARIALN.TTF", "ARIALNB.TTF", "ARIALNI.TTF", "ARIALNBI.TTF"]),
    fam("Calibri", ["calibri.ttf", "calibrib.ttf", "calibrii.ttf", "calibriz.ttf"]),
    fam("Calibri Light", ["calibril.ttf", "", "calibrili.ttf", ""]),
    fam("Candara", ["Candara.ttf", "Candarab.ttf", "Candarai.ttf", "Candaraz.ttf"]),
    fam("Corbel", ["corbel.ttf", "corbelb.ttf", "corbeli.ttf", "corbelz.ttf"]),
    fam("Franklin Gothic", ["framd.ttf", "", "framdit.ttf", ""]),
    fam("Trebuchet MS", ["trebuc.ttf", "trebucbd.ttf", "trebucit.ttf", "trebucbi.ttf"]),
    fam("Verdana", ["verdana.ttf", "verdanab.ttf", "verdanai.ttf", "verdanaz.ttf"]),
    fam("Tahoma", ["tahoma.ttf", "tahomabd.ttf", "", ""]),
    fam("Impact", ["impact.ttf", "", "", ""]),
    fam("Georgia", ["georgia.ttf", "georgiab.ttf", "georgiai.ttf", "georgiaz.ttf"]),
    fam("Cambria", ["cambria.ttc", "cambriab.ttf", "cambriai.ttf", "cambriaz.ttf"]),
    fam("Constantia", ["constan.ttf", "constanb.ttf", "constani.ttf", "constanz.ttf"]),
    fam("Palatino Linotype", ["pala.ttf", "palab.ttf", "palai.ttf", "palabi.ttf"]),
    fam("Times New Roman", ["times.ttf", "timesbd.ttf", "timesi.ttf", "timesbi.ttf"]),
    fam("Rockwell", ["ROCK.TTF", "ROCKB.TTF", "ROCKI.TTF", "ROCKBI.TTF"]),
    fam("Bodoni MT", ["BOD_R.TTF", "BOD_B.TTF", "BOD_I.TTF", "BOD_BI.TTF"]),
    fam("Consolas", ["consola.ttf", "consolab.ttf", "consolai.ttf", "consolaz.ttf"]),
    fam("Courier New", ["cour.ttf", "courbd.ttf", "couri.ttf", "courbi.ttf"]),
    fam("Comic Sans MS", ["comic.ttf", "comicbd.ttf", "comici.ttf", "comicz.ttf"]),
    fam("Segoe Print", ["segoepr.ttf", "segoeprb.ttf", "", ""]),
    fam("Segoe Script", ["segoesc.ttf", "segoescb.ttf", "", ""]),
    fam("Ink Free", ["Inkfree.ttf", "", "", ""]),
    fam("Gabriola", ["Gabriola.ttf", "", "", ""]),
];

/// Folders font files are installed in: the system's, then the user's own.
fn dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(w) = std::env::var_os("WINDIR") {
        v.push(Path::new(&w).join("Fonts"));
    } else if cfg!(windows) {
        v.push(PathBuf::from("C:\\Windows\\Fonts"));
    }
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        v.push(Path::new(&l).join("Microsoft\\Windows\\Fonts"));
    }
    v
}

fn find(file: &str) -> Option<PathBuf> {
    if file.is_empty() {
        return None;
    }
    dirs().into_iter().map(|d| d.join(file)).find(|p| p.is_file())
}

/// The family called `name` (any case).
pub fn family(name: &str) -> Option<&'static Family> {
    let name = name.trim();
    FAMILIES.iter().find(|f| f.name.eq_ignore_ascii_case(name))
}

/// True when `font` names a font file rather than a family.
pub fn is_file(font: &str) -> bool {
    let l = font.to_ascii_lowercase();
    l.ends_with(".ttf") || l.ends_with(".otf") || l.ends_with(".ttc")
}

/// The file to draw `font` with in this weight and slant: the face itself, or the
/// nearest the family has (bold italic → bold → italic → regular). None when the font
/// isn't installed.
pub fn face_file(font: &str, bold: bool, italic: bool) -> Option<PathBuf> {
    if is_file(font) {
        let p = PathBuf::from(font.trim());
        return p.is_file().then_some(p);
    }
    let f = family(font)?;
    let want = match (bold, italic) {
        (false, false) => [0, 0, 0, 0],
        (true, false) => [1, 0, 0, 0],
        (false, true) => [2, 0, 0, 0],
        (true, true) => [3, 1, 2, 0],
    };
    want.iter().find_map(|&i| find(f.files[i]))
}

/// Whether a face is the font's own (true) or will look plainer (false: e.g. a bold
/// title in a family without a bold face).
pub fn has_face(font: &str, bold: bool, italic: bool) -> bool {
    if is_file(font) {
        return face_file(font, bold, italic).is_some();
    }
    let i = (bold as usize) | ((italic as usize) << 1);
    family(font).is_some_and(|f| find(f.files[i]).is_some())
}

/// Names of the families installed here, in [`FAMILIES`] order.
pub fn installed() -> Vec<&'static str> {
    FAMILIES.iter().filter(|f| find(f.files[0]).is_some()).map(|f| f.name).collect()
}

/// Checks a font a title asks for: Ok with its canonical name, or an error that lists
/// what is installed.
pub fn check(font: &str) -> Result<String, String> {
    if is_file(font) {
        return match face_file(font, false, false) {
            Some(_) => Ok(font.trim().to_string()),
            None => Err(format!("font file not found: {font}")),
        };
    }
    match family(font) {
        Some(f) if find(f.files[0]).is_some() => Ok(f.name.to_string()),
        _ => Err(format!("unknown font {font:?}; installed: {}; or give the path of a .ttf/.otf file", installed().join(", "))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_resolve_by_name_with_face_fallback() {
        // Each family is listed once.
        for (i, f) in FAMILIES.iter().enumerate() {
            assert!(FAMILIES[i + 1..].iter().all(|g| !g.name.eq_ignore_ascii_case(f.name)), "{} twice", f.name);
            assert!(!f.files[0].is_empty(), "{} has no regular face", f.name);
        }
        assert_eq!(family("segoe ui").map(|f| f.name), Some("Segoe UI"));
        assert!(family("No Such Font").is_none());
        assert!(check("No Such Font").unwrap_err().contains("installed"));
        assert!(check("C:/nowhere/x.ttf").is_err());
        // On a machine with the font: names any case, faces fall back.
        if installed().contains(&"Arial Black") {
            assert_eq!(check("arial black").unwrap(), "Arial Black");
            let reg = face_file("Arial Black", false, false).unwrap();
            assert_eq!(face_file("Arial Black", true, true).unwrap(), reg);
            assert!(!has_face("Arial Black", true, false));
            // A file path works as a font too.
            let path = reg.to_string_lossy().to_string();
            assert_eq!(check(&path).unwrap(), path);
        }
    }
}
