//! Opening and closing the TV's apps (DIAL, what a phone uses). It never signs in anywhere.

use super::Error;
use super::net::{Url, header, http};

pub const DIAL: &str = "urn:dial-multiscreen-org:service:dial:1";

/// The ones worth offering: as DIAL calls them and as people do. YouTube has its own way in.
pub const APPS: [(&str, &str); 2] = [
    ("Netflix", "Netflix"),
    ("AmazonInstantVideo", "Prime Video"),
];

/// Where Hisense's TVs take these orders, when the search does not say it.
const HISENSE: u16 = 3367;

/// Where the TV takes orders for its apps, from the answer with its description.
pub fn base(head: &str, at: &Url) -> Option<String> {
    let url = Url::parse(&header(head, "application-url")?)?;
    (url.at.ip() == at.at.ip()).then(|| url.to_string().trim_end_matches('/').to_string())
}

/// The usual place, if there is something there.
pub fn usual_base(at: &Url) -> Option<String> {
    let base = format!("http://{}:{HISENSE}/apps", at.at.ip());
    is_open(&base, APPS[0].0).ok()?;
    Some(base)
}

fn at(base: &str, path: &str) -> Result<Url, Error> {
    Url::parse(&format!("{base}/{path}")).ok_or(Error::Silent)
}

/// Whether the app is open; an error when the TV does not have it.
pub fn is_open(base: &str, app: &str) -> Result<bool, Error> {
    let answer = http(&at(base, app)?, "GET", &[], "")?;
    let state = super::upnp::tag(&answer.body, "state").filter(|_| answer.status == 200);
    let state = state.ok_or(Error::Refused)?;
    Ok(matches!(state.as_str(), "running" | "starting"))
}

pub fn open(base: &str, app: &str) -> Result<(), Error> {
    let answer = http(&at(base, app)?, "POST", &[], "")?;
    done(answer.status)
}

pub fn close(base: &str, app: &str) -> Result<(), Error> {
    let answer = http(&at(base, &format!("{app}/run"))?, "DELETE", &[], "")?;
    done(answer.status)
}

fn done(status: u16) -> Result<(), Error> {
    if matches!(status, 200..=204) {
        Ok(())
    } else {
        Err(Error::Refused)
    }
}

#[cfg(test)]
mod tests {
    use super::super::net::fake;
    use super::*;

    #[test]
    fn opens_and_closes() {
        let (url, asked) = fake::tv(|request| {
            if request.starts_with("GET /apps/Netflix ") {
                fake::ok("<service><name>Netflix</name><state>running</state></service>")
            } else if request.starts_with("POST") {
                "HTTP/1.1 201 Created\r\nContent-Length: 0\r\n\r\n".into()
            } else if request.starts_with("DELETE") {
                fake::ok("")
            } else {
                "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n".into()
            }
        });
        let base = format!("http://{}/apps", url.at);
        assert_eq!(is_open(&base, "Netflix"), Ok(true));
        assert_eq!(is_open(&base, "YouTube"), Err(Error::Refused));
        assert_eq!(open(&base, "Netflix"), Ok(()));
        assert_eq!(close(&base, "Netflix"), Ok(()));
        let asked = asked.lock().unwrap();
        assert!(asked[3].starts_with("DELETE /apps/Netflix/run "));
    }

    #[test]
    fn the_description_says_where() {
        let at = Url::parse("http://192.0.2.7:3366/dd.xml").unwrap();
        let head = |ip| format!("HTTP/1.1 200 OK\r\nApplication-URL: http://{ip}:3367/apps/");
        assert_eq!(
            base(&head("192.0.2.7"), &at).as_deref(),
            Some("http://192.0.2.7:3367/apps")
        );
        assert_eq!(base(&head("192.0.2.9"), &at), None);
    }
}
