//! The folders where a new agent can start: the ones you already used Claude Code in, plus the
//! ones you add, minus the ones you take off the list. Nothing here touches the folders.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::history::Past;
use crate::spaces::{Space, Spaces};

/// What you chose, saved in `claude.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    /// Folders added by hand, the last one first.
    pub added: Vec<PathBuf>,
    /// Folders taken off the list.
    pub removed: Vec<PathBuf>,
    /// The space of what starts in a folder, when you changed it. It was its account, by its
    /// configuration's folder name, which is still the id of the first space of each one.
    pub accounts: BTreeMap<PathBuf, String>,
    /// What to call each account, by its configuration's folder name.
    pub names: BTreeMap<String, String>,
    /// The spaces, once you changed something about them.
    pub spaces: Vec<Space>,
    /// The space of a conversation you moved, or started in one, by the start of its id.
    pub chats: BTreeMap<String, String>,
    /// Accounts left without a space: what they have is not listed.
    pub hidden: Vec<String>,
    /// The account that conversations you took to another one were started with: in any other,
    /// Claude Code goes on with them as new ones.
    pub started: BTreeMap<String, PathBuf>,
}

fn file() -> Option<PathBuf> {
    crate::controller::settings_dir().map(|d| d.join("claude.json"))
}

impl Choices {
    pub fn load() -> Choices {
        file()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let (Some(file), Ok(text)) = (file(), serde_json::to_string_pretty(self)) {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(file, text);
        }
    }

    pub fn add(&mut self, folder: &Path) {
        self.remove(folder);
        self.removed.retain(|f| f != folder);
        self.added.insert(0, folder.to_path_buf());
    }

    pub fn remove(&mut self, folder: &Path) {
        self.added.retain(|f| f != folder);
        self.removed.retain(|f| f != folder);
        self.removed.push(folder.to_path_buf());
    }

    pub fn set_space(&mut self, folder: &Path, space: &Space) {
        self.accounts.insert(folder.to_path_buf(), space.id.clone());
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub path: PathBuf,
    /// Its space: the last one used there, or the one you chose.
    pub space: usize,
    /// Nobody has used Claude in it yet, that we know.
    pub fresh: bool,
}

/// The list, the ones you added first and then by last use. `exists` says whether a folder is
/// still there.
pub fn list(
    past: &[Past],
    choices: &Choices,
    spaces: &Spaces,
    exists: impl Fn(&Path) -> bool,
) -> Vec<Folder> {
    let used = past.iter().map(|p| p.folder.as_path());
    let mut list: Vec<Folder> = Vec::new();
    for path in choices.added.iter().map(PathBuf::as_path).chain(used) {
        let known = list.iter().any(|f| f.path == path);
        if known || choices.removed.iter().any(|r| r == path) || temporary(path) || !exists(path) {
            continue;
        }
        let last = past.iter().find(|p| p.folder == path);
        let chosen = choices.accounts.get(path).and_then(|id| spaces.at(id));
        let space = chosen.or_else(|| last.and_then(|p| spaces.of(&p.id, &p.config)));
        list.push(Folder {
            path: path.to_path_buf(),
            space: space.unwrap_or(0),
            fresh: last.is_none() && chosen.is_none(),
        });
    }
    list
}

/// A folder the system empties: nobody goes back to work there.
pub fn temporary(path: &Path) -> bool {
    ["/tmp", "/private", "/var"]
        .iter()
        .any(|t| path.starts_with(t))
}

/// The folders inside one, by name; hidden ones and app bundles are left out.
pub fn inside(path: &Path) -> std::io::Result<Vec<String>> {
    let mut names: Vec<String> = std::fs::read_dir(path)?
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.') && !n.ends_with(".app"))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    Ok(names)
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::agents::{Account, file_name};

    fn past(folder: &str, config: &str) -> Past {
        Past {
            id: folder.into(),
            config: config.into(),
            file: PathBuf::new(),
            folder: folder.into(),
            title: String::new(),
            you: String::new(),
            claude: String::new(),
            at: 0,
            away: None,
        }
    }

    #[test]
    fn each_folder_remembers_its_account() {
        let account = |config: &str| Account {
            config: config.into(),
            name: config.into(),
        };
        let accounts = [account("/me/.claude"), account("/me/.claude-home")];
        let past = [
            past("/w/shop", "/me/.claude-home"),
            past("/w/shop", "/me/.claude"),
            past("/w/api", "/me/.claude"),
            past("/tmp/x", "/me/.claude"),
            past("/w/deleted", "/me/.claude"),
        ];
        let mut choices = Choices::default();
        let show = |choices: &Choices| -> Vec<(String, usize, bool)> {
            list(&past, choices, &choices.spaces(&accounts), |p| {
                !p.ends_with("deleted")
            })
            .into_iter()
            .map(|f| (file_name(&f.path), f.space, f.fresh))
            .collect()
        };
        assert_eq!(
            show(&choices),
            [("shop".into(), 1, false), ("api".into(), 0, false)]
        );
        let home = choices.spaces(&accounts).list[1].clone();
        choices.set_space(Path::new("/w/api"), &home);
        choices.remove(Path::new("/w/shop"));
        choices.add(Path::new("/w/new"));
        assert_eq!(
            show(&choices),
            [("new".into(), 0, true), ("api".into(), 1, false)]
        );
        choices.add(Path::new("/w/shop"));
        assert_eq!(show(&choices)[0], ("shop".into(), 1, false));
        assert!(choices.removed.is_empty(), "adding it again brings it back");
    }
}
