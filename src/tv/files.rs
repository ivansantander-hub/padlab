//! What this computer can show on the TV: finding it, and handing it over. The TV asks for the
//! file by its address, so while it plays there is a small server here, for that TV and that file
//! only.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A folder, or something the TV can show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub folder: bool,
}

/// What the TV is told that a file is; `None` when it is nothing it can show.
pub fn mime(path: &Path) -> Option<&'static str> {
    let kind = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match kind.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "mpg" | "mpeg" => "video/mpeg",
        "ts" | "mts" | "m2ts" => "video/mp2ts",
        "wmv" => "video/x-ms-wmv",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" => "audio/aac",
        "flac" => "audio/flac",
        "wav" => "audio/x-wav",
        "ogg" => "audio/ogg",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        // The iPhone's photos: they are sent as JPEG.
        "heic" if cfg!(target_os = "macos") => "image/jpeg",
        _ => return None,
    })
}

/// Where to start looking.
pub fn places() -> Vec<Entry> {
    let home = crate::folders::home();
    [
        "Movies",
        "Videos",
        "Downloads",
        "Desktop",
        "Pictures",
        "Music",
    ]
    .into_iter()
    .map(|name| home.join(name))
    .filter(|path| path.is_dir())
    .chain(crate::folders::home().is_dir().then(crate::folders::home))
    .map(|path| Entry {
        name: crate::agents::file_name(&path),
        path,
        folder: true,
    })
    .collect()
}

/// What is in a folder: its folders by name, then what the TV can show, the newest first.
pub fn list(folder: &Path) -> io::Result<Vec<Entry>> {
    let mut folders = Vec::new();
    let mut files = Vec::new();
    for item in std::fs::read_dir(folder)?.flatten() {
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        // Follows links.
        let Ok(about) = std::fs::metadata(&path) else {
            continue;
        };
        let is_folder = about.is_dir();
        let entry = Entry {
            path,
            name,
            folder: is_folder,
        };
        // «Photos Library.photoslibrary» and the apps are folders only for the system.
        if is_folder && entry.path.extension().is_none() {
            folders.push(entry);
        } else if about.is_file() && mime(&entry.path).is_some() {
            files.push((about.modified().ok(), entry));
        }
    }
    folders.sort_by_key(|f| f.name.to_lowercase());
    files.sort_by(|(a, _), (b, _)| b.cmp(a));
    folders.extend(files.into_iter().map(|(_, entry)| entry));
    Ok(folders)
}

/// The file as the TV can read it: a photo in Apple's format becomes a JPEG next to the settings.
pub fn readable(path: &Path) -> io::Result<PathBuf> {
    let heic = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("heic"));
    if !heic {
        return Ok(path.to_path_buf());
    }
    let to = std::env::temp_dir().join(format!("padlab-tv-{}.jpg", std::process::id()));
    let made = std::process::Command::new("sips")
        .args(["-s", "format", "jpeg"])
        .arg(path)
        .arg("--out")
        .arg(&to)
        .output()?;
    if made.status.success() {
        Ok(to)
    } else {
        Err(io::Error::other("sips"))
    }
}

/// A file within the TV's reach, until this is dropped.
pub struct Server {
    pub url: String,
    at: SocketAddr,
    stop: Arc<AtomicBool>,
    open: Arc<Mutex<Vec<TcpStream>>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // It waits for someone to come.
        let _ = TcpStream::connect_timeout(&self.at, Duration::from_millis(300));
        for stream in self
            .open
            .lock()
            .into_iter()
            .flat_map(|mut o| std::mem::take(&mut *o))
        {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }
}

/// Offers `file` to `tv` only, from this computer's address `me`.
pub fn serve(file: &Path, mime: &'static str, me: Ipv4Addr, tv: Ipv4Addr) -> io::Result<Server> {
    File::open(file)?;
    let listener = TcpListener::bind((me, 0))?;
    let at = listener.local_addr()?;
    let kind = file.extension().unwrap_or_default().to_string_lossy();
    // Its name says nothing, and cannot be guessed.
    let path = format!("/{:016x}{:016x}.{kind}", chance(), chance());
    let url = format!("http://{at}{path}");
    let stop = Arc::new(AtomicBool::new(false));
    let open = Arc::new(Mutex::new(Vec::new()));
    let (stopped, streams, file) = (Arc::clone(&stop), Arc::clone(&open), file.to_path_buf());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            if stopped.load(Ordering::Relaxed) {
                return;
            }
            let Ok(stream) = stream else { continue };
            if stream.peer_addr().map(|a| a.ip()).ok() != Some(IpAddr::V4(tv)) {
                continue;
            }
            if let (Ok(copy), Ok(mut streams)) = (stream.try_clone(), streams.lock()) {
                // The ones that ended are forgotten.
                streams.retain(|s: &TcpStream| s.peer_addr().is_ok());
                streams.push(copy);
            }
            let (file, path) = (file.clone(), path.clone());
            std::thread::spawn(move || {
                let _ = give(&stream, &file, &path, mime);
                let _ = stream.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    Ok(Server {
        url,
        at,
        stop,
        open,
    })
}

fn chance() -> u64 {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(std::time::Instant::now())
}

fn give(mut stream: &TcpStream, file: &Path, path: &str, mime: &str) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut first = String::new();
    let mut range = None;
    let mut lines = BufReader::new(stream.take(16 * 1024));
    lines.read_line(&mut first)?;
    loop {
        let mut line = String::new();
        if lines.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("range")
        {
            range = Some(value.trim().to_string());
        }
    }
    let mut words = first.split_whitespace();
    let method = words.next().unwrap_or_default();
    if words.next() != Some(path) || !matches!(method, "GET" | "HEAD") {
        return stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
    }
    let mut file = File::open(file)?;
    let size = file.metadata()?.len();
    let part = match range.as_deref().map(|r| span(r, size)) {
        Some(None) => {
            let refused = format!(
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\n\
                 Content-Length: 0\r\n\r\n"
            );
            return stream.write_all(refused.as_bytes());
        }
        Some(part) => part,
        None => None,
    };
    let (from, length) = part.unwrap_or((0, size));
    let status = if part.is_some() {
        let last = from + length - 1;
        format!("206 Partial Content\r\nContent-Range: bytes {from}-{last}/{size}")
    } else {
        "200 OK".into()
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {length}\r\n\
         Accept-Ranges: bytes\r\ntransferMode.dlna.org: Streaming\r\n\
         contentFeatures.dlna.org: DLNA.ORG_OP=01\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes())?;
    if method == "GET" {
        file.seek(SeekFrom::Start(from))?;
        io::copy(&mut file.take(length), &mut stream)?;
    }
    Ok(())
}

/// `bytes=5-`, `bytes=5-9` or `bytes=-5`: where it starts and how long it is.
fn span(range: &str, size: u64) -> Option<(u64, u64)> {
    let (from, to) = range
        .strip_prefix("bytes=")?
        .split(',')
        .next()?
        .split_once('-')?;
    let last = size.checked_sub(1)?;
    let (from, to) = match (from.trim().parse::<u64>(), to.trim().parse::<u64>()) {
        (Ok(from), Ok(to)) => (from, to.min(last)),
        (Ok(from), Err(_)) => (from, last),
        (Err(_), Ok(end)) if end > 0 => (size.saturating_sub(end), last),
        _ => return None,
    };
    (from <= to).then(|| (from, to - from + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("padlab-tv-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn ask(at: SocketAddr, request: &str) -> String {
        let mut stream = TcpStream::connect(at).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn reads_what_part_is_asked_for() {
        assert_eq!(span("bytes=5-", 10), Some((5, 5)));
        assert_eq!(span("bytes=2-4", 10), Some((2, 3)));
        assert_eq!(span("bytes=2-99", 10), Some((2, 8)));
        assert_eq!(span("bytes=-3", 10), Some((7, 3)));
        assert_eq!(span("bytes=10-", 10), None);
        assert_eq!(span("bytes=0-", 0), None);
        assert_eq!(span("lines=1-2", 10), None);
    }

    #[test]
    fn gives_the_file_whole_or_in_parts_and_nothing_else() {
        let folder = folder("serve");
        let file = folder.join("a.mp4");
        std::fs::write(&file, "0123456789").unwrap();
        let me = Ipv4Addr::LOCALHOST;
        let server = serve(&file, "video/mp4", me, me).unwrap();
        let path = server.url.rsplit_once('/').unwrap().1.to_string();
        let whole = ask(server.at, &format!("GET /{path} HTTP/1.1\r\n\r\n"));
        assert!(whole.starts_with("HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\n"));
        assert!(whole.ends_with("\r\n\r\n0123456789"));
        let part = ask(
            server.at,
            &format!("GET /{path} HTTP/1.1\r\nrange: bytes=3-5\r\n\r\n"),
        );
        assert!(part.contains("Content-Range: bytes 3-5/10\r\n") && part.ends_with("\r\n\r\n345"));
        let head = ask(server.at, &format!("HEAD /{path} HTTP/1.1\r\n\r\n"));
        assert!(head.contains("Content-Length: 10\r\n") && head.ends_with("\r\n\r\n"));
        assert!(ask(server.at, "GET /a.mp4 HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"));
        let at = server.at;
        drop(server);
        std::thread::sleep(Duration::from_millis(100));
        assert!(TcpStream::connect(at).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn no_one_but_the_tv_gets_it() {
        let folder = folder("other");
        let file = folder.join("a.mp3");
        std::fs::write(&file, "x").unwrap();
        let tv = Ipv4Addr::new(192, 0, 2, 7);
        let server = serve(&file, "audio/mpeg", Ipv4Addr::LOCALHOST, tv).unwrap();
        let mut stream = TcpStream::connect(server.at).unwrap();
        let _ = stream.write_all(b"GET / HTTP/1.1\r\n\r\n");
        let mut answer = Vec::new();
        let _ = stream.read_to_end(&mut answer);
        assert!(answer.is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn lists_folders_and_what_can_be_shown() {
        let folder = folder("list");
        for name in ["b.mp4", "notes.txt", ".hidden.mp4", "a.JPG"] {
            std::fs::write(folder.join(name), "x").unwrap();
        }
        std::fs::create_dir_all(folder.join("Trip")).unwrap();
        std::fs::create_dir_all(folder.join("Some.app")).unwrap();
        let mut names: Vec<_> = list(&folder).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names.remove(0), "Trip");
        names.sort();
        assert_eq!(names, ["a.JPG", "b.mp4"]);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
