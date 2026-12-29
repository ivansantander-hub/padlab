//! The spaces that keep the conversations apart: work, home, a project… Each has a name, a mark and
//! the Claude account its new conversations use. Several may share an account: then a conversation
//! moves between them by being listed elsewhere. To another account it is copied, and Claude Code
//! goes on with it as a new one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::agents::{Account, file_name};
use crate::folders::Choices;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Space {
    /// The first of an account has its folder's name, as the accounts had before there were spaces.
    pub id: String,
    pub name: String,
    /// An SF Symbol.
    pub icon: String,
    /// The Claude Code configuration of its account.
    pub config: PathBuf,
}

/// The marks to choose from.
pub const ICONS: [&str; 12] = [
    "briefcase",
    "house",
    "folder",
    "star",
    "heart",
    "book",
    "hammer",
    "gamecontroller",
    "music.note",
    "film",
    "graduationcap",
    "leaf",
];

/// The start of a session's id, which is also the id of its background job.
pub fn short(id: &str) -> String {
    id.chars().take(8).collect()
}

/// The spaces and what is in each one.
#[derive(Clone, Debug, Default)]
pub struct Spaces {
    pub list: Vec<Space>,
    /// The space of a conversation, by the start of its id, when you chose it.
    chats: BTreeMap<String, String>,
}

impl Spaces {
    /// The one you chose for this conversation, or the first one of its account.
    pub fn of(&self, id: &str, config: &Path) -> Option<usize> {
        // One that was moved to another account is no longer in the first one.
        let here = |space: &String| {
            let mut list = self.list.iter();
            list.position(|s| s.id == *space && s.config == config)
        };
        let chosen = self.chats.get(&short(id)).and_then(here);
        chosen.or_else(|| self.list.iter().position(|s| s.config == config))
    }

    pub fn at(&self, id: &str) -> Option<usize> {
        self.list.iter().position(|s| s.id == id)
    }
}

/// Only what is in one of them.
#[derive(Clone, Debug)]
pub struct Only {
    pub spaces: Arc<Spaces>,
    pub which: usize,
}

impl Only {
    pub fn has(&self, session: &crate::sessions::Session) -> bool {
        self.spaces.of(&session.id, &session.config) == Some(self.which)
    }
}

impl Choices {
    /// The spaces, with one for each account that has none, unless you took it off.
    pub fn spaces(&self, accounts: &[Account]) -> Spaces {
        let mut list = self.spaces.clone();
        for account in accounts {
            let id = file_name(&account.config);
            let known = list.iter().any(|s| s.config == account.config);
            if known || self.hidden.contains(&id) {
                continue;
            }
            list.push(Space {
                icon: ICONS[usize::from(!list.is_empty())].into(),
                name: account.name.clone(),
                config: account.config.clone(),
                id,
            });
        }
        Spaces {
            list,
            chats: self.chats.clone(),
        }
    }

    pub fn put(&mut self, chat: &str, space: &Space) {
        self.chats.insert(short(chat), space.id.clone());
    }

    /// Another conversation that came from this one: it stays where it was.
    pub fn put_beside(&mut self, chat: &str, from: &str) {
        if let Some(space) = self.chats.get(&short(from)).cloned() {
            self.chats.insert(short(chat), space);
        }
    }

    /// It went to a space of another account.
    pub fn move_to(&mut self, chat: &str, from: &Path, space: &Space) {
        let first = self.started.entry(short(chat));
        first.or_insert_with(|| from.to_path_buf());
        self.put(chat, space);
    }

    /// Whether another account started it: Claude Code goes on with it only as a new one.
    pub fn is_foreign(&self, chat: &str, config: &Path) -> bool {
        self.started.get(&short(chat)).is_some_and(|c| c != config)
    }

    /// Adds a space and returns its id.
    pub fn add_space(&mut self, name: &str, config: &Path) -> String {
        let account = file_name(config);
        let taken = |id: &String| self.spaces.iter().any(|s| s.id == *id);
        let mut ids = (1..).map(|n| match n {
            1 => account.clone(),
            n => format!("{account}#{n}"),
        });
        let id = ids.find(|id| !taken(id)).unwrap_or_default();
        self.hidden.retain(|h| *h != account);
        let used = |icon: &&&str| !self.spaces.iter().any(|s| s.icon == ***icon);
        self.spaces.push(Space {
            id: id.clone(),
            name: name.into(),
            icon: (*ICONS.iter().find(used).unwrap_or(&ICONS[2])).into(),
            config: config.to_path_buf(),
        });
        id
    }

    /// Takes a space off. Its conversations go to the first one left of the same account; without
    /// any, they stay on the disk and are not listed.
    pub fn remove_space(&mut self, id: &str) {
        let Some(at) = self.spaces.iter().position(|s| s.id == id) else {
            return;
        };
        let gone = self.spaces.remove(at);
        self.chats.retain(|_, s| s != id);
        self.accounts.retain(|_, s| s != id);
        if !self.spaces.iter().any(|s| s.config == gone.config) {
            self.hidden.push(file_name(&gone.config));
        }
    }
}

/// A folder for another account of Claude Code, which asks to sign in the first time.
pub fn new_config(home: &Path, name: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let plain = |c: char| {
        let c = c.to_lowercase().next().unwrap_or(c);
        match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            'ñ' => 'n',
            c if c.is_ascii_alphanumeric() => c,
            _ => '-',
        }
    };
    let slug: String = name.chars().map(plain).collect();
    let slug: Vec<_> = slug.split('-').filter(|w| !w.is_empty()).collect();
    let slug = if slug.is_empty() {
        "account".into()
    } else {
        slug.join("-")
    };
    let mut names = (1..).map(|n| match n {
        1 => home.join(format!(".claude-{slug}")),
        n => home.join(format!(".claude-{slug}-{n}")),
    });
    names.find(|n| !taken(n)).unwrap_or_default()
}

/// Who an account belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub email: String,
    /// It is a company's, whose administrators may read what is in it.
    pub company: bool,
}

pub fn owner(config: &Path) -> Option<Owner> {
    let own = config.join(".claude.json");
    let file = if config.ends_with(".claude") && !own.is_file() {
        config.with_file_name(".claude.json")
    } else {
        own
    };
    let text = std::fs::read(file).ok()?;
    let all: serde_json::Value = serde_json::from_slice(&text).ok()?;
    let account = &all["oauthAccount"];
    let kind = account["organizationType"].as_str().unwrap_or_default();
    Some(Owner {
        email: account["emailAddress"].as_str()?.to_string(),
        company: kind.contains("team") || kind.contains("enterprise"),
    })
}

/// Where Claude Code keeps the conversations of a folder, among the ones of its account. A project
/// that moved may have there a link to its old name, and another account has only the names.
fn place_of(file: &Path, folder: &Path) -> String {
    let here = file.parent().unwrap_or(file);
    let folder = folder.canonicalize().unwrap_or_else(|_| folder.into());
    let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
    let now: String = folder.to_string_lossy().chars().map(plain).collect();
    let linked = here.with_file_name(&now).canonicalize();
    if linked.is_ok_and(|l| here.canonicalize().is_ok_and(|h| h == l)) {
        now
    } else {
        file_name(here)
    }
}

/// Copies a conversation to another account and archives the one that was here. Nothing is deleted
/// and nothing that is there is lost.
pub fn copy(file: &Path, folder: &Path, to: &Path) -> Result<(), String> {
    let error = |e: std::io::Error| t!("spaces.not_copied", error = e);
    let place = to.join("projects").join(place_of(file, folder));
    let target = place.join(file.file_name().unwrap_or_default());
    std::fs::create_dir_all(&place).map_err(error)?;
    if target.is_file() && !goes_on(&target, file).map_err(error)? {
        return Err(t!("spaces.another_there").into());
    }
    // Complete or not at all.
    let partial = target.with_extension("partial");
    std::fs::copy(file, &partial).map_err(error)?;
    std::fs::rename(&partial, &target).map_err(error)?;
    let beside = file.with_extension("");
    if beside.is_dir() {
        copy_folder(&beside, &target.with_extension("")).map_err(error)?;
    }
    crate::history::put_aside(&target, false).map_err(error)?;
    crate::history::put_aside(file, true).map_err(error)
}

/// Whether the second file is the first one with more at its end.
fn goes_on(before: &Path, after: &Path) -> std::io::Result<bool> {
    use std::io::Read;

    let mut start = std::io::BufReader::new(std::fs::File::open(before)?);
    let mut whole = std::io::BufReader::new(std::fs::File::open(after)?);
    let (mut a, mut b) = ([0_u8; 64 << 10], [0_u8; 64 << 10]);
    loop {
        let read = start.read(&mut a)?;
        if read == 0 {
            return Ok(true);
        }
        match whole.read_exact(&mut b[..read]) {
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
            other => other?,
        }
        if a[..read] != b[..read] {
            return Ok(false);
        }
    }
}

fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)?.flatten() {
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type()?.is_dir() {
            copy_folder(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accounts() -> [Account; 2] {
        [("/me/.claude", "Work"), ("/me/.claude-home", "Home")].map(|(config, name)| Account {
            config: config.into(),
            name: name.into(),
        })
    }

    #[test]
    fn each_account_has_a_space_and_may_have_more() {
        let mut choices = Choices::default();
        let names = |c: &Choices| {
            let list = c.spaces(&accounts()).list;
            list.into_iter().map(|s| s.name).collect::<Vec<_>>()
        };
        assert_eq!(names(&choices), ["Work", "Home"]);
        choices.spaces = choices.spaces(&accounts()).list;
        let games = choices.add_space("Games", Path::new("/me/.claude-home"));
        assert_eq!(names(&choices), ["Work", "Home", "Games"]);
        // By your choice, or the first of its account.
        let home = Path::new("/me/.claude-home");
        let of = |c: &Choices, id: &str, config: &Path| c.spaces(&accounts()).of(id, config);
        assert_eq!(of(&choices, "12345678-aa", home), Some(1));
        let third = choices.spaces[2].clone();
        choices.put("12345678-aa", &third);
        choices.put_beside("87654321-bb", "12345678-aa");
        assert_eq!(of(&choices, "12345678-aa", home), Some(2));
        assert_eq!(of(&choices, "87654321-bb", home), Some(2));
        let work = Path::new("/me/.claude");
        assert_eq!(of(&choices, "12345678-aa", work), Some(0), "not there");
        // Without its space it goes to another of the account; without any, it is not listed.
        choices.remove_space(".claude-home");
        assert_eq!(names(&choices), ["Work", "Games"]);
        assert_eq!(of(&choices, "1", home), Some(1));
        choices.remove_space(&games);
        assert_eq!(names(&choices), ["Work"]);
        assert_eq!(of(&choices, "1", home), None);
        choices.add_space("Home again", home);
        assert_eq!(names(&choices), ["Work", "Home again"]);
    }

    #[test]
    fn another_account_gets_a_folder_of_its_own() {
        let new = |name: &str| new_config(Path::new("/me"), name, |p| p.ends_with(".claude-uni"));
        assert_eq!(
            new("Diseño & Música"),
            Path::new("/me/.claude-diseno-musica")
        );
        assert_eq!(new("Uni"), Path::new("/me/.claude-uni-2"));
        assert_eq!(new("¿?"), Path::new("/me/.claude-account"));
    }

    #[test]
    fn a_conversation_goes_to_another_account_and_comes_back() {
        let root = std::env::temp_dir().join(format!("padlab-spaces-{}", std::process::id()));
        let (a, b) = (root.join("a"), root.join("b"));
        let file = a.join("projects/-w-shop/chat.jsonl");
        let there = b.join("projects/-w-shop/chat.jsonl");
        let read = |file: &Path| std::fs::read_to_string(file).unwrap_or_default();
        let archived = |file: &Path| read(&file.with_extension("").join("archived.json"));
        std::fs::create_dir_all(file.with_extension("").join("subagents")).expect("a folder");
        std::fs::write(&file, "one\n").expect("a file");
        std::fs::write(file.with_extension("").join("subagents/x.jsonl"), "x").expect("a file");
        let folder = root.join("shop");
        assert_eq!(copy(&file, &folder, &b), Ok(()));
        assert_eq!(read(&there), "one\n");
        assert_eq!(
            read(&there.with_extension("").join("subagents/x.jsonl")),
            "x"
        );
        assert_eq!(read(&file), "one\n", "nothing is deleted");
        assert!(archived(&file).contains("true") && archived(&there).contains("false"));
        std::fs::write(&there, "one\ntwo\n").expect("a file");
        assert_eq!(copy(&there, &folder, &a), Ok(()));
        assert_eq!(read(&file), "one\ntwo\n");
        // Each went on by its side: neither takes the place of the other.
        std::fs::write(&file, "one\nother\n").expect("a file");
        assert!(copy(&there, &folder, &a).is_err());
        assert_eq!(read(&file), "one\nother\n");
        // The project moved, and here its new name leads to the old one.
        #[cfg(unix)]
        {
            std::fs::create_dir_all(&folder).expect("a folder");
            let real = folder.canonicalize().expect("it is there");
            let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
            let now: String = real.to_string_lossy().chars().map(plain).collect();
            let link = a.join("projects").join(&now);
            std::os::unix::fs::symlink(a.join("projects/-w-shop"), link).expect("a link");
            let c = root.join("c");
            assert_eq!(copy(&file, &folder, &c), Ok(()));
            assert!(c.join("projects").join(now).join("chat.jsonl").is_file());
        }
        let _ = std::fs::remove_dir_all(root);
    }
}
