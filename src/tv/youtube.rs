//! YouTube on the TV through its «Lounge», the way a phone sends it a video. It uses the session
//! that is open on the TV and keeps no password: only the screen's id, which the TV gives once in
//! exchange for the code it shows.

use std::sync::OnceLock;
use std::time::Duration;

use serde_json::Value;

use super::Error;

const LOUNGE: &str = "https://www.youtube.com/api/lounge";
const SEARCH: &str = "https://www.youtube.com/youtubei/v1/search?prettyPrint=false";
const TIMEOUT: Duration = Duration::from_secs(8);
/// How many a search shows.
const RESULTS: usize = 12;
/// The digits of the code on the TV.
pub const DIGITS: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Video {
    pub id: String,
    pub title: String,
    pub channel: String,
    /// `3:45`; empty for what is live.
    pub length: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Pause,
    Play,
    Next,
    Previous,
}

/// One for all, so the connection is kept from one order to the next.
fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .user_agent("Mozilla/5.0")
            .build()
            .into()
    })
}

fn read(answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<String, Error> {
    let mut answer = answer.map_err(|e| match e {
        ureq::Error::StatusCode(_) => Error::Refused,
        _ => Error::Offline,
    })?;
    answer
        .body_mut()
        .read_to_string()
        .map_err(|_| Error::Offline)
}

fn post(url: &str, form: &[(&str, &str)]) -> Result<String, Error> {
    read(agent().post(url).send_form(form.iter().copied()))
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_default()
}

/// The screen's id for the code that the TV shows.
pub fn pair(code: &str) -> Result<String, Error> {
    let code: String = code.chars().filter(char::is_ascii_digit).collect();
    if code.len() != DIGITS {
        return Err(Error::Code);
    }
    let url = format!("{LOUNGE}/pairing/get_screen");
    let answer = post(&url, &[("pairing_code", &code)]).map_err(|e| match e {
        Error::Refused => Error::Code,
        other => other,
    })?;
    let id = &json(&answer)["screen"]["screenId"];
    id.as_str().map(str::to_string).ok_or(Error::Code)
}

/// The open link with the TV, good for one order.
fn connect(screen: &str) -> Result<String, Error> {
    let url = format!("{LOUNGE}/pairing/get_lounge_token_batch");
    let answer = json(&post(&url, &[("screen_ids", screen)])?);
    let token = answer["screens"][0]["loungeToken"].as_str();
    let token = token.ok_or(Error::Unpaired)?;
    let url = format!("{LOUNGE}/pairing/get_screen_availability");
    let answer = json(&post(&url, &[("lounge_token", token)])?);
    if answer["screens"][0]["status"] != "online" {
        return Err(Error::YouTubeClosed);
    }
    let url = format!("{LOUNGE}/bc/bind?RID=1&VER=8&CVER=1&auth_failure_option=send_error");
    let answer = post(
        &url,
        &[
            ("app", "web"),
            ("mdx-version", "3"),
            ("name", "PadLab"),
            ("id", "padlab"),
            ("device", "REMOTE_CONTROL"),
            ("capabilities", "que,dsdtr,atp"),
            ("magnaKey", "cloudPairedDevice"),
            ("ui", "false"),
            ("theme", "cl"),
            ("loungeIdToken", token),
        ],
    )?;
    let session = between(&answer, "[\"c\",\"").ok_or(Error::YouTubeClosed)?;
    let group = between(&answer, "[\"S\",\"").ok_or(Error::YouTubeClosed)?;
    let query: Vec<String> = [
        ("name", "PadLab"),
        ("loungeIdToken", token),
        ("SID", session),
        ("gsessionid", group),
        ("device", "REMOTE_CONTROL"),
        ("app", "youtube-desktop"),
        ("VER", "8"),
        ("v", "2"),
        ("RID", "2"),
        ("AID", "5"),
    ]
    .iter()
    .map(|(name, value)| format!("{name}={}", encoded(value)))
    .collect();
    Ok(format!("{LOUNGE}/bc/bind?{}", query.join("&")))
}

fn order(screen: &str, action: &str, with: &[(&str, &str)]) -> Result<(), Error> {
    let url = connect(screen)?;
    let mut form = vec![("count", "1"), ("ofs", "1"), ("req0__sc", action)];
    form.extend(with);
    post(&url, &form).map(drop)
}

/// Plays it, and then what goes with it.
pub fn play(screen: &str, video: &Video) -> Result<(), Error> {
    let mix = format!("RD{}", video.id);
    order(
        screen,
        "setPlaylist",
        &[
            ("req0_videoId", &video.id),
            ("req0_listId", &mix),
            ("req0_currentIndex", "0"),
        ],
    )
}

pub fn press(screen: &str, key: Key) -> Result<(), Error> {
    let action = match key {
        Key::Pause => "pause",
        Key::Play => "play",
        Key::Next => "next",
        Key::Previous => "previous",
    };
    order(screen, action, &[])
}

/// The videos for these words, the best first.
pub fn search(words: &str) -> Result<Vec<Video>, Error> {
    let body = serde_json::json!({
        "context": { "client": {
            "clientName": "WEB",
            "clientVersion": "2.20261201.00.00",
            "hl": crate::i18n::lang().code(),
        } },
        "query": words,
        // Only videos.
        "params": "EgIQAQ==",
    });
    let found = videos(&json(&read(agent().post(SEARCH).send_json(&body))?));
    if found.is_empty() {
        return Err(Error::Nothing);
    }
    Ok(found)
}

fn videos(answer: &Value) -> Vec<Video> {
    let text = |value: &Value| -> String {
        let runs = value["runs"].as_array().into_iter().flatten();
        let whole: String = runs.filter_map(|r| r["text"].as_str()).collect();
        if whole.is_empty() {
            value["simpleText"].as_str().unwrap_or_default().to_string()
        } else {
            whole
        }
    };
    let sections = &answer["contents"]["twoColumnSearchResultsRenderer"]["primaryContents"]["sectionListRenderer"]
        ["contents"];
    let sections = sections.as_array().into_iter().flatten();
    sections
        .filter_map(|s| s["itemSectionRenderer"]["contents"].as_array())
        .flatten()
        .filter_map(|item| {
            let video = &item["videoRenderer"];
            Some(Video {
                id: video["videoId"].as_str()?.to_string(),
                title: text(&video["title"]),
                channel: text(&video["ownerText"]),
                length: text(&video["lengthText"]),
            })
        })
        .take(RESULTS)
        .collect()
}

/// The text between `marker` and the next quote.
fn between<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    text.split_once(marker)?.1.split('"').next()
}

fn encoded(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_that_is_not_whole_is_not_sent() {
        assert_eq!(pair("123 456"), Err(Error::Code));
    }

    #[test]
    fn reads_the_link_and_writes_its_address() {
        let answer = "51\n[[0,[\"c\",\"SID1\",\"\",8]],[1,[\"S\",\"group\"]]]";
        assert_eq!(between(answer, "[\"c\",\""), Some("SID1"));
        assert_eq!(between(answer, "[\"S\",\""), Some("group"));
        assert_eq!(between(answer, "[\"x\",\""), None);
        assert_eq!(encoded("a b.C-1"), "a%20b.C-1");
    }

    #[test]
    fn lists_only_videos() {
        let answer = serde_json::json!({ "contents": { "twoColumnSearchResultsRenderer": {
            "primaryContents": { "sectionListRenderer": { "contents": [
                { "itemSectionRenderer": { "contents": [
                    { "adSlotRenderer": {} },
                    { "videoRenderer": {
                        "videoId": "abc",
                        "title": { "runs": [{ "text": "One " }, { "text": "song" }] },
                        "ownerText": { "runs": [{ "text": "Band" }] },
                        "lengthText": { "simpleText": "3:45" }
                    } }
                ] } },
                { "continuationItemRenderer": {} }
            ] } }
        } } });
        let expected = Video {
            id: "abc".into(),
            title: "One song".into(),
            channel: "Band".into(),
            length: "3:45".into(),
        };
        assert_eq!(videos(&answer), [expected]);
        assert_eq!(videos(&Value::Null), []);
    }
}
