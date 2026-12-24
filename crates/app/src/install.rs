//! Finds an installed copy of the game and its save files. Both are only read.

use std::path::{Path, PathBuf};

/// Steam number of the game.
const APP: &str = "322170";

pub struct Install {
    /// Folder with graphics, songs and levels.
    pub resources: PathBuf,
    /// Folder with save files and downloaded songs, if there is one.
    pub saves: Option<PathBuf>,
}

impl Install {
    /// `FERROHOP_RESOURCES` and `FERROHOP_SAVES` win over what Steam says.
    pub fn find() -> Option<Self> {
        let variable = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let libraries = libraries();
        let resources = variable("FERROHOP_RESOURCES").or_else(|| {
            let folder = |l: &PathBuf| l.join("steamapps/common/Geometry Dash/Resources");
            libraries.iter().map(folder).find(|p| p.is_dir())
        })?;
        let saves = variable("FERROHOP_SAVES").or_else(|| {
            let data = "pfx/drive_c/users/steamuser/AppData/Local/GeometryDash";
            let folder = |l: &PathBuf| l.join("steamapps/compatdata").join(APP).join(data);
            let windows = variable("LOCALAPPDATA").map(|p| p.join("GeometryDash"));
            libraries.iter().map(folder).chain(windows).find(|p| p.is_dir())
        });
        Some(Self { resources, saves })
    }
}

fn libraries() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let roots = [
        home.join(".local/share/Steam"),
        home.join(".steam/steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        PathBuf::from("C:/Program Files (x86)/Steam"),
    ];
    let mut out = Vec::new();
    for root in roots.iter().filter(|r| r.is_dir()) {
        out.push(root.clone());
        let list = root.join("steamapps/libraryfolders.vdf");
        out.extend(library_paths(&std::fs::read_to_string(list).unwrap_or_default()));
    }
    out
}

/// Lines look like `"path"  "/some/folder"`.
fn library_paths(text: &str) -> Vec<PathBuf> {
    let path = |line: &str| {
        let value = line.trim().strip_prefix("\"path\"")?.trim();
        let value = value.strip_prefix('"')?.strip_suffix('"')?;
        Some(Path::new(&value.replace("\\\\", "\\")).to_owned())
    };
    text.lines().filter_map(path).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_steam_libraries() {
        let text = "\"0\"\n{\n\t\"path\"\t\t\"/home/a b/Steam\"\n\t\"label\"\t\"path\"\n}\n\
                    \"1\"\n{\n\t\"path\"\t\t\"D:\\\\Games\"\n}";
        let expected = ["/home/a b/Steam", "D:\\Games"].map(PathBuf::from);
        assert_eq!(library_paths(text), expected);
    }
}
