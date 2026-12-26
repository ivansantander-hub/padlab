//! A TV as UPnP sees it: what it says it is, its volume, and playing what it is given an address
//! for (DLNA).

use std::time::Duration;

use super::Error;
use super::net::{Url, http};

pub const RENDERER: &str = "urn:schemas-upnp-org:device:MediaRenderer:1";
const VOLUME: &str = "urn:schemas-upnp-org:service:RenderingControl:1";
const PLAY: &str = "urn:schemas-upnp-org:service:AVTransport:1";

/// The text inside the first tag with this name.
pub fn tag(xml: &str, name: &str) -> Option<String> {
    let mut rest = xml;
    loop {
        let from = rest.find(&format!("<{name}"))? + 1 + name.len();
        rest = &rest[from..];
        // `<name>` or `<name attribute="…">`, not `<nameLonger>`.
        if rest.starts_with(['>', ' ', '\t', '\r', '\n']) {
            break;
        }
    }
    let inside = &rest[rest.find('>')? + 1..];
    let text = &inside[..inside.find(&format!("</{name}>"))?];
    Some(plain(text.trim()))
}

fn plain(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// What a device says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Description {
    pub name: String,
    pub maker: String,
    pub model: String,
    pub id: String,
    /// Where its volume and its player take orders.
    pub volume: Option<String>,
    pub play: Option<String>,
}

pub fn describe(xml: &str, at: &Url) -> Description {
    let control = |service: &str| {
        let part = xml
            .split("<service>")
            .skip(1)
            .find(|part| tag(part, "serviceType").as_deref() == Some(service))?;
        at.join(&tag(part, "controlURL")?).map(|u| u.to_string())
    };
    let of = |name| tag(xml, name).unwrap_or_default();
    Description {
        name: of("friendlyName"),
        maker: of("manufacturer"),
        model: of("modelName"),
        id: of("UDN"),
        volume: control(VOLUME),
        play: control(PLAY),
    }
}

fn call(url: &str, service: &str, action: &str, inside: &str) -> Result<String, Error> {
    let url = Url::parse(url).ok_or(Error::Silent)?;
    let body = format!(
        "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body>\
         <u:{action} xmlns:u=\"{service}\"><InstanceID>0</InstanceID>{inside}</u:{action}>\
         </s:Body></s:Envelope>"
    );
    let order = format!("\"{service}#{action}\"");
    let headers = [
        ("Content-Type", "text/xml; charset=\"utf-8\""),
        ("SOAPACTION", order.as_str()),
    ];
    let answer = http(&url, "POST", &headers, &body)?;
    if answer.status == 200 {
        Ok(answer.body)
    } else {
        Err(Error::Refused)
    }
}

pub fn volume(url: &str) -> Result<u8, Error> {
    let answer = call(url, VOLUME, "GetVolume", "<Channel>Master</Channel>")?;
    let volume = tag(&answer, "CurrentVolume").and_then(|v| v.parse().ok());
    volume.ok_or(Error::Refused)
}

pub fn set_volume(url: &str, volume: u8) -> Result<(), Error> {
    let inside = format!("<Channel>Master</Channel><DesiredVolume>{volume}</DesiredVolume>");
    call(url, VOLUME, "SetVolume", &inside).map(drop)
}

/// Gives the TV something to play, by its address.
pub fn load(url: &str, media: &str, mime: &str, title: &str) -> Result<(), Error> {
    let class = match mime.split('/').next() {
        Some("image") => "object.item.imageItem.photo",
        Some("audio") => "object.item.audioItem.musicTrack",
        _ => "object.item.videoItem",
    };
    let about = format!(
        "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\">\
         <item id=\"0\" parentID=\"-1\" restricted=\"1\"><dc:title>{}</dc:title>\
         <upnp:class>{class}</upnp:class>\
         <res protocolInfo=\"http-get:*:{mime}:DLNA.ORG_OP=01\">{}</res></item></DIDL-Lite>",
        escaped(title),
        escaped(media)
    );
    let inside = format!(
        "<CurrentURI>{}</CurrentURI><CurrentURIMetaData>{}</CurrentURIMetaData>",
        escaped(media),
        escaped(&about)
    );
    call(url, PLAY, "SetAVTransportURI", &inside).map(drop)
}

pub fn play(url: &str) -> Result<(), Error> {
    call(url, PLAY, "Play", "<Speed>1</Speed>").map(drop)
}

pub fn pause(url: &str) -> Result<(), Error> {
    call(url, PLAY, "Pause", "").map(drop)
}

pub fn stop(url: &str) -> Result<(), Error> {
    call(url, PLAY, "Stop", "").map(drop)
}

pub fn seek(url: &str, to: Duration) -> Result<(), Error> {
    let s = to.as_secs();
    let at = format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
    let inside = format!("<Unit>REL_TIME</Unit><Target>{at}</Target>");
    call(url, PLAY, "Seek", &inside).map(drop)
}

/// What its player is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Player {
    Playing,
    Paused,
    /// Getting ready.
    Moving,
    Stopped,
}

pub fn player(url: &str) -> Result<Player, Error> {
    let answer = call(url, PLAY, "GetTransportInfo", "")?;
    let state = tag(&answer, "CurrentTransportState").ok_or(Error::Refused)?;
    Ok(match state.as_str() {
        "PLAYING" => Player::Playing,
        "PAUSED_PLAYBACK" => Player::Paused,
        "TRANSITIONING" => Player::Moving,
        _ => Player::Stopped,
    })
}

/// How far it is, and how long the whole is (zero when the TV does not know).
pub fn position(url: &str) -> Result<(Duration, Duration), Error> {
    let answer = call(url, PLAY, "GetPositionInfo", "")?;
    let of = |name| tag(&answer, name).and_then(|t| time(&t));
    Ok((
        of("RelTime").unwrap_or_default(),
        of("TrackDuration").unwrap_or_default(),
    ))
}

/// `1:02:03` or `00:00:05.250`.
fn time(text: &str) -> Option<Duration> {
    let text = text.split('.').next()?;
    let mut seconds = 0;
    for part in text.split(':') {
        seconds = seconds * 60 + part.parse::<u64>().ok()?;
    }
    Some(Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use super::super::net::fake;
    use super::*;

    const XML: &str = r#"<root><device><friendlyName>Tom &amp; Ana</friendlyName>
        <manufacturer>SmartTV</manufacturer><manufacturerURL>x</manufacturerURL>
        <modelName>Renderer</modelName><UDN>uuid:one</UDN><serviceList>
        <service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType>
        <controlURL>/control/play</controlURL></service>
        <service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType>
        <controlURL>/control/sound</controlURL></service></serviceList></device></root>"#;

    #[test]
    fn knows_where_the_tv_takes_orders() {
        let at = Url::parse("http://192.0.2.7:38400/desc.xml").unwrap();
        let tv = describe(XML, &at);
        assert_eq!(
            (tv.name.as_str(), tv.maker.as_str(), tv.id.as_str()),
            ("Tom & Ana", "SmartTV", "uuid:one")
        );
        assert_eq!(
            tv.volume.as_deref(),
            Some("http://192.0.2.7:38400/control/sound")
        );
        assert_eq!(
            tv.play.as_deref(),
            Some("http://192.0.2.7:38400/control/play")
        );
    }

    #[test]
    fn a_tag_is_not_one_that_starts_the_same() {
        let xml = "<a><nameLong>1</nameLong><name x=\"2\">3</name></a>";
        assert_eq!(tag(xml, "name").as_deref(), Some("3"));
        assert_eq!(tag(xml, "other"), None);
    }

    #[test]
    fn reads_the_volume_and_asks_for_another() {
        let (url, asked) =
            fake::tv(|_| fake::ok("<s:Envelope><CurrentVolume>20</CurrentVolume></s:Envelope>"));
        assert_eq!(volume(&url.to_string()).unwrap(), 20);
        set_volume(&url.to_string(), 24).unwrap();
        let asked = asked.lock().unwrap();
        assert!(asked[0].contains("RenderingControl:1#GetVolume\""));
        assert!(asked[1].contains("<DesiredVolume>24</DesiredVolume></u:SetVolume>"));
    }

    #[test]
    fn what_it_plays_goes_with_its_title() {
        let (url, asked) = fake::tv(|_| fake::ok(""));
        let media = "http://192.0.2.1:5000/ab/a%20b.mp4";
        load(&url.to_string(), media, "video/mp4", "Tom & <Ana>").unwrap();
        let asked = asked.lock().unwrap()[0].clone();
        let (_, body) = asked.split_once("\r\n\r\n").unwrap();
        assert_eq!(tag(body, "CurrentURI").as_deref(), Some(media));
        let about = tag(body, "CurrentURIMetaData").unwrap();
        assert_eq!(tag(&about, "dc:title").as_deref(), Some("Tom & <Ana>"));
        assert!(about.contains("object.item.videoItem"));
    }

    #[test]
    fn tells_an_error_from_no_answer() {
        let (url, _) = fake::tv(|_| "HTTP/1.1 500 No\r\nContent-Length: 0\r\n\r\n".into());
        assert_eq!(play(&url.to_string()), Err(Error::Refused));
    }

    #[test]
    fn reads_times() {
        assert_eq!(time("1:02:03"), Some(Duration::from_secs(3723)));
        assert_eq!(time("00:00:05.250"), Some(Duration::from_secs(5)));
        assert_eq!(time("NOT_IMPLEMENTED"), None);
    }
}
