//! The levels to choose from and what the player has reached in them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ferrohop_level::{Class, Level, LevelEntry, object_type, read_levels};
use ferrohop_render::Error;

use crate::install::Install;

/// Name and song file of the levels that come with the game.
const MAIN: [(&str, &str); 22] = [
    ("Stereo Madness", "StereoMadness"),
    ("Back On Track", "BackOnTrack"),
    ("Polargeist", "Polargeist"),
    ("Dry Out", "DryOut"),
    ("Base After Base", "BaseAfterBase"),
    ("Cant Let Go", "CantLetGo"),
    ("Jumper", "Jumper"),
    ("Time Machine", "TimeMachine"),
    ("Cycles", "Cycles"),
    ("xStep", "xStep"),
    ("Clutterfunk", "Clutterfunk"),
    ("Theory of Everything", "TheoryOfEverything"),
    ("Electroman Adventures", "Electroman"),
    ("Clubstep", "Clubstep"),
    ("Electrodynamix", "Electrodynamix"),
    ("Hexagon Force", "HexagonForce"),
    ("Blast Processing", "BlastProcessing"),
    ("Theory of Everything 2", "TheoryOfEverything2"),
    ("Geometrical Dominator", "GeometricalDominator"),
    ("Deadlocked", "Deadlocked"),
    ("Fingerdash", "Fingerdash"),
    ("Dash", "Dash"),
];

pub struct Item {
    pub name: String,
    pub creator: String,
    pub song: Option<PathBuf>,
    /// Name in the progress file.
    pub key: String,
    source: Source,
}

enum Source {
    File(PathBuf),
    Entry(LevelEntry),
}

impl Item {
    pub fn from_entry(entry: LevelEntry, install: Option<&Install>) -> Self {
        let song = install.and_then(|i| song(&entry, i));
        let name = if entry.name.is_empty() { "Unnamed" } else { &entry.name };
        // Tabs and line breaks separate values in the progress file.
        let clean = |s: &str| s.replace(char::is_control, " ");
        Self {
            name: clean(name),
            creator: clean(&entry.creator),
            song,
            key: clean(&format!("saved:{}:{}", entry.creator, entry.name)),
            source: Source::Entry(entry),
        }
    }

    pub fn load(&self) -> Result<Level, Error> {
        match &self.source {
            Source::Entry(entry) => Ok(entry.parse()?),
            Source::File(path) => {
                let bytes = std::fs::read(path)?;
                let entry = read_levels(&bytes)?.into_iter().next().ok_or("no level inside")?;
                Ok(entry.parse()?)
            }
        }
    }
}

fn song(entry: &LevelEntry, install: &Install) -> Option<PathBuf> {
    let path = if entry.custom_song > 0 {
        install.saves.as_ref()?.join(format!("{}.mp3", entry.custom_song))
    } else {
        let (_, file) = MAIN.get(entry.song as usize)?;
        install.resources.join(format!("{file}.mp3"))
    };
    Some(path).filter(|p| p.is_file())
}

/// Music of a main level, found by the name of its file.
pub fn main_song(file: &str, install: Option<&Install>) -> Option<PathBuf> {
    let install = install?;
    let path = Path::new(file);
    if path.parent()?.canonicalize().ok()?
        != install.resources.join("levels").canonicalize().ok()?
    {
        return None;
    }
    let number: usize = path.file_stem()?.to_str()?.parse().ok()?;
    let (_, song) = MAIN.get(number.checked_sub(1)?)?;
    Some(install.resources.join(format!("{song}.mp3")))
}

/// Main levels first, then created and downloaded ones from the save files.
pub fn levels(install: &Install) -> Vec<Item> {
    let mut out = Vec::new();
    for (i, (name, song)) in MAIN.iter().enumerate() {
        let path = install.resources.join(format!("levels/{}.txt", i + 1));
        if path.is_file() {
            out.push(Item {
                name: (*name).into(),
                creator: String::new(),
                song: Some(install.resources.join(format!("{song}.mp3"))).filter(|p| p.is_file()),
                key: format!("main:{}", i + 1),
                source: Source::File(path),
            });
        }
    }
    for file in ["CCLocalLevels.dat", "CCGameManager.dat"] {
        let Some(path) = install.saves.as_ref().map(|s| s.join(file)) else { continue };
        let Ok(bytes) = std::fs::read(&path) else { continue };
        match read_levels(&bytes) {
            Ok(entries) => {
                let playable = entries.into_iter().filter(|e| !e.data.is_empty());
                out.extend(playable.map(|e| Item::from_entry(e, Some(install))));
            }
            Err(e) => eprintln!("{file}: {e}"),
        }
    }
    out
}

/// What of a level this program can handle so far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Support {
    /// Share of the objects that are known, from 0 to 1.
    pub known: f32,
    /// Levels in which one walks freely cannot be played yet.
    pub platformer: bool,
}

impl Support {
    pub fn of(level: &Level) -> Self {
        let is_known = |id| object_type(id).is_some_and(|k| k.class != Class::Trigger);
        // Triggers are invisible and do not say much about how it looks.
        let trigger = |id| matches!(id, 22..=34 | 55..=59 | 899..=901 | 1006..=1007 | 1049 | 1268 | 1346..=1347 | 1520 | 1585 | 1595 | 1611..=1616 | 1811..=1819 | 104 | 105 | 915);
        let mut count = (0, 0);
        for o in level.objects.iter().filter(|o| !trigger(o.id)) {
            count.0 += usize::from(is_known(o.id));
            count.1 += 1;
        }
        Self {
            known: if count.1 == 0 { 1.0 } else { count.0 as f32 / count.1 as f32 },
            platformer: level.settings.get("kA22").is_some_and(|v| v == "1"),
        }
    }

    /// Too much is missing to beat the level fairly.
    pub fn incomplete(&self) -> bool {
        self.known < 0.97
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Record {
    /// Best results in percent.
    pub normal: u32,
    pub practice: u32,
    pub attempts: u32,
    pub coins: u32,
}

#[derive(Default)]
pub struct Progress {
    path: Option<PathBuf>,
    records: BTreeMap<String, Record>,
}

impl Progress {
    /// Reads `progress.tsv` from the data folder of the user.
    pub fn load() -> Self {
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")))
            .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from));
        let path = data.map(|d| d.join("ferrohop/progress.tsv"));
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        Self { path, records: parse(&text.unwrap_or_default()) }
    }

    pub fn get(&self, key: &str) -> Record {
        self.records.get(key).copied().unwrap_or_default()
    }

    /// Changes a record and saves everything if that made a difference.
    pub fn update(&mut self, key: &str, change: impl FnOnce(&mut Record)) {
        let record = self.records.entry(key.to_owned()).or_default();
        let old = *record;
        change(record);
        if *record != old
            && let Some(path) = &self.path
            && let Err(e) = save(path, &self.records)
        {
            eprintln!("cannot save progress to {}: {e}", path.display());
        }
    }
}

fn parse(text: &str) -> BTreeMap<String, Record> {
    let line = |line: &str| {
        let mut f = line.split('\t');
        let key = f.next()?.to_owned();
        let mut number = || f.next()?.parse::<u32>().ok();
        let (normal, practice) = (number()?.min(100), number()?.min(100));
        let record = Record { normal, practice, attempts: number()?, coins: number().unwrap_or(0) };
        Some((key, record))
    };
    text.lines().filter_map(line).collect()
}

fn save(path: &Path, records: &BTreeMap<String, Record>) -> std::io::Result<()> {
    let mut text = String::new();
    for (key, r) in records {
        text += &format!("{key}\t{}\t{}\t{}\t{}\n", r.normal, r.practice, r.attempts, r.coins);
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // Written next to it first: a crash cannot leave half a file.
    let new = path.with_extension("tsv.new");
    std::fs::write(&new, text)?;
    std::fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_survives_saving_and_damage() {
        let folder = std::env::temp_dir().join(format!("ferrohop-test-{}", std::process::id()));
        let path = folder.join("progress.tsv");
        let mut progress = Progress { path: Some(path.clone()), ..Default::default() };
        let record = Record { normal: 42, practice: 100, attempts: 7, coins: 2 };
        progress.update("main:1", |r| *r = record);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        let read = parse(&(text + "broken\nmain:2\tx\t1\t1\n"));
        assert_eq!(read, BTreeMap::from([("main:1".to_owned(), record)]));
    }
}
