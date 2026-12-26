//! Talking to what is on the same network: the search that finds the TVs (SSDP) and plain HTTP.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

use super::Error;

const TIMEOUT: Duration = Duration::from_secs(3);
/// How long the search listens: the TVs are asked to answer within two seconds.
const LISTEN: Duration = Duration::from_millis(2600);
const GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);
/// The longest answer read: a description is a few thousand bytes.
const LONGEST: usize = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub head: String,
    pub body: String,
}

/// `http://192.0.2.7:3367/apps` in parts. Only addresses, not names: it is what TVs give, and it
/// keeps what they say from sending PadLab anywhere else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    pub at: SocketAddrV4,
    pub path: String,
}

impl Url {
    pub fn parse(url: &str) -> Option<Url> {
        let rest = url.trim().strip_prefix("http://")?;
        let slash = rest.find('/').unwrap_or(rest.len());
        let (host, path) = rest.split_at(slash);
        let (host, port) = host.split_once(':').unwrap_or((host, "80"));
        Some(Url {
            at: SocketAddrV4::new(host.parse().ok()?, port.parse().ok()?),
            path: if path.is_empty() { "/" } else { path }.to_string(),
        })
    }

    /// Another path in the same place, or a whole address of its own.
    pub fn join(&self, path: &str) -> Option<Url> {
        if path.starts_with("http://") {
            return Url::parse(path).filter(|u| u.at.ip() == self.at.ip());
        }
        let slash = if path.starts_with('/') { "" } else { "/" };
        Some(Url {
            at: self.at,
            path: format!("{slash}{path}"),
        })
    }
}

impl std::fmt::Display for Url {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "http://{}{}", self.at, self.path)
    }
}

/// One request. An answer with an error status is an answer too.
pub fn http(
    url: &Url,
    method: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Result<Answer, Error> {
    let mut stream = TcpStream::connect_timeout(&SocketAddr::V4(url.at), TIMEOUT)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut request = format!("{method} {} HTTP/1.1\r\nHost: {}\r\n", url.path, url.at);
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    let length = body.len();
    request.push_str(&format!(
        "Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    ));
    stream.write_all(request.as_bytes())?;
    let mut bytes = Vec::new();
    let mut part = [0; 4096];
    // Some TVs leave the connection open after their answer.
    while !is_whole(&bytes) && bytes.len() < LONGEST {
        match stream.read(&mut part) {
            Ok(0) | Err(_) => break,
            Ok(n) => bytes.extend_from_slice(&part[..n]),
        }
    }
    answer(&bytes).ok_or(Error::Silent)
}

/// Where the headers end.
fn split(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let at = bytes.windows(4).position(|w| w == b"\r\n\r\n")?;
    Some((&bytes[..at], &bytes[at + 4..]))
}

fn is_whole(bytes: &[u8]) -> bool {
    let Some((head, body)) = split(bytes) else {
        return false;
    };
    let head = String::from_utf8_lossy(head);
    if let Some(length) = header(&head, "content-length").and_then(|l| l.parse().ok()) {
        return body.len() >= length;
    }
    let chunked = header(&head, "transfer-encoding").is_some_and(|t| t.contains("chunked"));
    chunked && body.ends_with(b"0\r\n\r\n")
}

fn answer(bytes: &[u8]) -> Option<Answer> {
    let (head, body) = split(bytes)?;
    let head = String::from_utf8_lossy(head).into_owned();
    let status = head.split_whitespace().nth(1)?.parse().ok()?;
    let chunked = header(&head, "transfer-encoding").is_some_and(|t| t.contains("chunked"));
    let body = if chunked { joined(body) } else { body.to_vec() };
    Some(Answer {
        status,
        head,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

/// A body sent in chunks, in one piece.
fn joined(mut rest: &[u8]) -> Vec<u8> {
    let mut whole = Vec::new();
    while let Some(end) = rest.windows(2).position(|w| w == b"\r\n") {
        let size = String::from_utf8_lossy(&rest[..end]);
        let size = size.split(';').next().unwrap_or_default().trim();
        let Ok(size) = usize::from_str_radix(size, 16) else {
            break;
        };
        let from = end + 2;
        let Some(chunk) = rest
            .get(from..from.saturating_add(size))
            .filter(|_| size > 0)
        else {
            break;
        };
        whole.extend_from_slice(chunk);
        rest = rest.get(from + size + 2..).unwrap_or_default();
    }
    whole
}

/// A header's value, whatever its case.
pub fn header(head: &str, name: &str) -> Option<String> {
    head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then(|| value.trim().to_string())
    })
}

/// Asks the network who offers any of these, and returns where each one describes itself.
pub fn search(wanted: &[&str]) -> Result<Vec<Url>, Error> {
    let mut sockets = Vec::new();
    let mut failed = None;
    for me in addresses() {
        match ask(me, wanted) {
            Ok(socket) => sockets.push(socket),
            Err(error) => failed = Some(error),
        }
    }
    if sockets.is_empty() {
        return Err(match failed {
            // macOS keeps an app without its permission from the local network this way.
            Some(e) if cfg!(target_os = "macos") && e.kind() == HOST_UNREACHABLE => Error::Blocked,
            _ => Error::Silent,
        });
    }
    let mut found: Vec<Url> = Vec::new();
    let end = Instant::now() + LISTEN;
    let mut buffer = [0; 2048];
    while Instant::now() < end {
        for socket in &sockets {
            let Ok((n, from)) = socket.recv_from(&mut buffer) else {
                continue;
            };
            let text = String::from_utf8_lossy(&buffer[..n]);
            let place = header(&text, "location").and_then(|l| Url::parse(&l));
            // Only about itself.
            if let Some(url) = place.filter(|u| IpAddr::V4(*u.at.ip()) == from.ip())
                && !found.contains(&url)
            {
                found.push(url);
            }
        }
    }
    Ok(found)
}

const HOST_UNREACHABLE: std::io::ErrorKind = std::io::ErrorKind::HostUnreachable;

/// Sends the search out of the card with this address, so a VPN does not swallow it.
fn ask(me: Ipv4Addr, wanted: &[&str]) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Socket, Type};
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, None)?;
    socket.bind(&SocketAddr::from((me, 0)).into())?;
    socket.set_multicast_if_v4(&me)?;
    let socket = UdpSocket::from(socket);
    socket.set_read_timeout(Some(Duration::from_millis(120)))?;
    // Three times: these messages get lost.
    for _ in 0..3 {
        for target in wanted {
            let text = format!(
                "M-SEARCH * HTTP/1.1\r\nHOST: {GROUP}\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\n\
                 ST: {target}\r\n\r\n"
            );
            socket.send_to(text.as_bytes(), GROUP)?;
        }
    }
    Ok(socket)
}

/// This computer's own addresses in its home or office networks, without VPNs.
#[cfg(unix)]
fn addresses() -> Vec<Ipv4Addr> {
    let mut list = Vec::new();
    let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `getifaddrs` fills `first` with a list that lives until `freeifaddrs`; each entry is
    // read before that, and its address only as IPv4 when its family says so.
    unsafe {
        if libc::getifaddrs(&raw mut first) != 0 {
            return list;
        }
        let mut next = first;
        while let Some(card) = next.as_ref() {
            next = card.ifa_next;
            let flags = card.ifa_flags as libc::c_int;
            let usable = flags & libc::IFF_UP != 0
                && flags & libc::IFF_MULTICAST != 0
                && flags & (libc::IFF_LOOPBACK | libc::IFF_POINTOPOINT) == 0;
            if !usable || card.ifa_addr.is_null() {
                continue;
            }
            if i32::from((*card.ifa_addr).sa_family) == libc::AF_INET {
                let address = card.ifa_addr.cast::<libc::sockaddr_in>().read_unaligned();
                let address = Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr));
                if address.is_private() {
                    list.push(address);
                }
            }
        }
        libc::freeifaddrs(first);
    }
    list
}

#[cfg(not(unix))]
fn addresses() -> Vec<Ipv4Addr> {
    address_towards(*GROUP.ip()).into_iter().collect()
}

/// The address this computer has for that one. Nothing is sent.
pub fn address_towards(other: Ipv4Addr) -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((other, 1900)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(me) => Some(me),
        IpAddr::V6(_) => None,
    }
}

#[cfg(test)]
pub mod fake {
    //! A TV that is not one: it answers here what the test says.

    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};
    use std::sync::{Arc, Mutex};

    use super::Url;

    /// What it was asked, whole.
    pub type Asked = Arc<Mutex<Vec<String>>>;

    pub fn tv(answer: impl Fn(&str) -> String + Send + 'static) -> (Url, Asked) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Asked::default();
        let heard = Arc::clone(&asked);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut bytes = Vec::new();
                let mut part = [0; 4096];
                while !super::is_whole(&bytes) {
                    match stream.read(&mut part) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => bytes.extend_from_slice(&part[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&bytes).into_owned();
                let reply = answer(&request);
                heard.lock().unwrap().push(request);
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        let url = Url {
            at: SocketAddrV4::new(Ipv4Addr::LOCALHOST, port),
            path: "/".into(),
        };
        (url, asked)
    }

    pub fn ok(body: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_parts_of_an_address() {
        let url = Url::parse("http://192.0.2.7:3367/apps/").unwrap();
        assert_eq!(
            (url.at.port(), url.path.as_str(), url.to_string().as_str()),
            (3367, "/apps/", "http://192.0.2.7:3367/apps/")
        );
        assert_eq!(Url::parse("http://192.0.2.7").unwrap().path, "/");
        assert_eq!(Url::parse("http://example.com/x"), None);
        assert_eq!(Url::parse("https://192.0.2.7/x"), None);
    }

    #[test]
    fn a_tv_only_speaks_for_itself() {
        let url = Url::parse("http://192.0.2.7:80/dd.xml").unwrap();
        assert_eq!(url.join("control/a").unwrap().path, "/control/a");
        assert!(url.join("http://192.0.2.7:99/a").is_some());
        assert_eq!(url.join("http://192.0.2.8/a"), None);
    }

    #[test]
    fn puts_chunks_together() {
        let bytes = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x\r\nde\r\n0\r\n\r\n";
        assert!(is_whole(bytes));
        assert_eq!(answer(bytes).unwrap().body, "abcde");
        assert!(!is_whole(&bytes[..60]));
    }

    #[test]
    fn finds_a_header_whatever_its_case() {
        let head = "HTTP/1.1 200 OK\r\nApplication-URL: http://192.0.2.7:3367/apps/";
        assert_eq!(
            header(head, "application-url").as_deref(),
            Some("http://192.0.2.7:3367/apps/")
        );
        assert_eq!(header(head, "location"), None);
    }

    #[test]
    fn asks_and_reads_the_answer() {
        let (url, asked) = fake::tv(|_| fake::ok("hello"));
        let answer = http(&url, "POST", &[("X-Test", "1")], "body").unwrap();
        assert_eq!((answer.status, answer.body.as_str()), (200, "hello"));
        let asked = asked.lock().unwrap()[0].clone();
        assert!(asked.starts_with("POST / HTTP/1.1\r\n") && asked.ends_with("\r\n\r\nbody"));
        assert!(asked.contains("X-Test: 1\r\n") && asked.contains("Content-Length: 4\r\n"));
    }
}
