//! Pauses what is playing while you talk to Claude with Y, and resumes it afterwards — like
//! macOS Dictation does, so music or a video does not get into the microphone.
//!
//! Core Audio says which processes are sending sound out; only media apps count (browsers,
//! Music, Spotify, QuickTime, VLC…), never calls. A page can send sound out without having
//! anything to pause, and then macOS answers the play/pause key by opening Music: so the key is
//! pressed only when the system has a player, and it plays. It is pressed again when the voice
//! stops only if PadLab was the one that paused and that player is still there, stopped, so it
//! never starts something you did not have playing.

// Most of this module feeds the macOS backend; elsewhere it only builds (portable stubs).
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Bundle id prefixes of apps whose sound the play/pause key controls (helpers included: their
/// ids extend the app's).
const MEDIA: &[&str] = &[
    "com.brave.Browser",
    "com.google.Chrome",
    "com.microsoft.edgemac",
    "company.thebrowser.Browser",
    "org.mozilla.firefox",
    "com.apple.Safari",
    "com.apple.WebKit",
    "com.apple.Music",
    "com.apple.podcasts",
    "com.apple.TV",
    "com.apple.QuickTimePlayerX",
    "com.spotify.client",
    "org.videolan.vlc",
    "com.colliderli.iina",
    "tv.plex",
];

/// Whether a process with this bundle id plays media the play/pause key controls.
pub fn is_media(bundle: &str) -> bool {
    MEDIA.iter().any(|prefix| {
        bundle == *prefix
            || bundle
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('.'))
    })
}

/// When PadLab paused the media, if it did.
static PAUSED: Mutex<Option<Instant>> = Mutex::new(None);

/// After a pause Core Audio keeps reporting sound for a few seconds; past this, sound means the
/// user pressed play again.
const SETTLE: Duration = Duration::from_secs(4);

/// The voice turned on (`true`) or off. Runs on its own thread; never blocks the pad.
pub fn voice(on: bool) {
    std::thread::spawn(move || apply(on));
}

static TURN: Mutex<()> = Mutex::new(());

/// What [`voice`] does, on the calling thread. Returns what it did.
pub fn apply(on: bool) -> &'static str {
    // Asking for the player takes a moment: a voice that is over at once waits for its pause.
    let _turn = TURN.lock();
    if on {
        if !mac::media_playing() || mac::player() != Some(true) {
            return "nothing playing";
        }
        mac::press(mac::PLAY);
        if let Ok(mut paused) = PAUSED.lock() {
            *paused = Some(Instant::now());
        }
        "paused"
    } else {
        let Some(since) = PAUSED.lock().ok().and_then(|mut p| p.take()) else {
            return "not paused by PadLab";
        };
        if since.elapsed() > SETTLE && mac::media_playing() {
            return "already playing again";
        }
        match mac::player() {
            None => return "the player is gone",
            // Right after pausing it may still say it plays.
            Some(true) if since.elapsed() > SETTLE => return "already playing again",
            Some(_) => {}
        }
        mac::press(mac::PLAY);
        "resumed"
    }
}

/// The app that has the system's player.
pub fn player_app() -> Option<String> {
    mac::player_app()
}

/// A key of the keyboard's top row.
pub fn press(key: isize) {
    mac::press(key);
}

/// What was paused by the voice stays as it is.
pub fn forget() {
    let _turn = TURN.lock();
    if let Ok(mut paused) = PAUSED.lock() {
        *paused = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Track {
    Pause,
    Play,
    Next,
    Previous,
}

/// Does it with what plays. The voice that asked for it had paused it: after a pause it stays so.
/// Returns false when there is nothing to do it with.
pub fn track(order: Track) -> bool {
    let ours = if order == Track::Pause {
        let _turn = TURN.lock();
        PAUSED.lock().ok().and_then(|mut p| p.take()).is_some()
    } else {
        apply(false) == "resumed"
    };
    match order {
        Track::Pause | Track::Play if ours => true,
        Track::Pause => {
            let plays = mac::player() == Some(true);
            if plays {
                mac::press(mac::PLAY);
            }
            plays
        }
        Track::Play => {
            // Without a player macOS opens Music, which is what was asked for.
            if mac::player() != Some(true) {
                mac::press(mac::PLAY);
            }
            true
        }
        Track::Next | Track::Previous => {
            let there = ours || mac::player().is_some();
            if there {
                mac::press(if order == Track::Next {
                    mac::NEXT
                } else {
                    mac::PREVIOUS
                });
            }
            there
        }
    }
}

/// What the system said about its player.
fn answer(said: &str) -> Option<bool> {
    match said.trim() {
        "playing" => Some(true),
        "paused" => Some(false),
        _ => None,
    }
}

/// Whether a media app is playing (for `padlab media`).
pub fn playing() -> bool {
    mac::media_playing()
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::c_void;

    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2::{class, rc::autoreleasepool};

    use super::is_media;

    const fn fourcc(code: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*code)
    }

    #[repr(C)]
    struct Address {
        selector: u32,
        scope: u32,
        element: u32,
    }

    const SYSTEM_OBJECT: u32 = 1;
    const PROCESS_LIST: u32 = fourcc(b"prs#");
    const BUNDLE_ID: u32 = fourcc(b"pbid");
    const RUNNING_OUTPUT: u32 = fourcc(b"piro");
    const GLOBAL: u32 = fourcc(b"glob");

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectGetPropertyDataSize(
            object: u32,
            address: *const Address,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
        ) -> i32;
        fn AudioObjectGetPropertyData(
            object: u32,
            address: *const Address,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
            data: *mut c_void,
        ) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(object: *const c_void);
    }

    fn address(selector: u32) -> Address {
        Address {
            selector,
            scope: GLOBAL,
            element: 0,
        }
    }

    fn processes() -> Vec<u32> {
        let address = address(PROCESS_LIST);
        let mut size = 0_u32;
        // SAFETY: documented Core Audio calls; the buffer is as large as Core Audio says.
        unsafe {
            if AudioObjectGetPropertyDataSize(
                SYSTEM_OBJECT,
                &raw const address,
                0,
                std::ptr::null(),
                &raw mut size,
            ) != 0
            {
                return Vec::new();
            }
            let mut ids = vec![0_u32; size as usize / 4];
            if AudioObjectGetPropertyData(
                SYSTEM_OBJECT,
                &raw const address,
                0,
                std::ptr::null(),
                &raw mut size,
                ids.as_mut_ptr().cast(),
            ) != 0
            {
                return Vec::new();
            }
            ids.truncate(size as usize / 4);
            ids
        }
    }

    fn running_output(process: u32) -> bool {
        let address = address(RUNNING_OUTPUT);
        let mut value = 0_u32;
        let mut size = 4_u32;
        // SAFETY: a UInt32 property read into a UInt32.
        let status = unsafe {
            AudioObjectGetPropertyData(
                process,
                &raw const address,
                0,
                std::ptr::null(),
                &raw mut size,
                (&raw mut value).cast(),
            )
        };
        status == 0 && value != 0
    }

    fn bundle_id(process: u32) -> String {
        let address = address(BUNDLE_ID);
        let mut text: *const c_void = std::ptr::null();
        let mut size = u32::try_from(std::mem::size_of::<*const c_void>()).unwrap_or(8);
        // SAFETY: the property is a CFStringRef we own (+1) and release; read through NSString,
        // which is toll-free bridged.
        unsafe {
            let status = AudioObjectGetPropertyData(
                process,
                &raw const address,
                0,
                std::ptr::null(),
                &raw mut size,
                (&raw mut text).cast(),
            );
            if status != 0 || text.is_null() {
                return String::new();
            }
            let string: &AnyObject = &*text.cast::<AnyObject>();
            let out = autoreleasepool(|_| {
                let utf8: *const std::ffi::c_char = msg_send![string, UTF8String];
                if utf8.is_null() {
                    String::new()
                } else {
                    std::ffi::CStr::from_ptr(utf8)
                        .to_string_lossy()
                        .into_owned()
                }
            });
            CFRelease(text);
            out
        }
    }

    /// Whether a media app is sending sound out right now.
    pub fn media_playing() -> bool {
        processes()
            .into_iter()
            .filter(|p| running_output(*p))
            .any(|p| is_media(&bundle_id(p)))
    }

    /// What the play/pause key would reach. Only Apple's own programs may ask since macOS 15.4, and
    /// `osascript` is one.
    const PLAYER: &str = r"ObjC.import('Foundation');
        $.NSBundle.bundleWithPath('/System/Library/PrivateFrameworks/MediaRemote.framework/').load;
        const now = $.NSClassFromString('MRNowPlayingRequest');
        const path = now.localNowPlayingPlayerPath;
        path.isNil() || path.client.isNil() ? 'none' : now.localIsPlaying ? 'playing' : 'paused'";

    /// Whether the system has a player and it plays; `None` without one, or if it cannot be known.
    pub fn player() -> Option<bool> {
        let said = std::process::Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", PLAYER])
            .output()
            .ok()?;
        super::answer(&String::from_utf8_lossy(&said.stdout))
    }

    /// The bundle id of the app that the play/pause key would reach.
    pub fn player_app() -> Option<String> {
        const APP: &str = r"ObjC.import('Foundation');
            $.NSBundle.bundleWithPath('/System/Library/PrivateFrameworks/MediaRemote.framework/').load;
            const path = $.NSClassFromString('MRNowPlayingRequest').localNowPlayingPlayerPath;
            const client = path.isNil() ? path : path.client;
            const parent = client.isNil() ? client : client.parentApplicationBundleIdentifier;
            client.isNil() ? '' : ObjC.unwrap(parent.isNil() ? client.bundleIdentifier : parent)";
        let said = std::process::Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", APP])
            .output()
            .ok()?;
        let app = String::from_utf8_lossy(&said.stdout).trim().to_string();
        (!app.is_empty()).then_some(app)
    }

    /// The media keys: `NX_KEYTYPE_PLAY` and the ones beside it.
    pub const PLAY: isize = 16;
    pub const NEXT: isize = 17;
    pub const PREVIOUS: isize = 18;

    /// Presses and releases a media key.
    pub fn press(key: isize) {
        const SYSTEM_DEFINED: usize = 14;
        const MEDIA_KEY: i16 = 8;
        for down in [true, false] {
            let flags: usize = if down { 0xa00 } else { 0xb00 };
            let data1: isize = (key << 16) | (if down { 0xa } else { 0xb } << 8);
            autoreleasepool(|_| {
                // SAFETY: documented NSEvent / CGEvent calls; pointers checked.
                unsafe {
                    let event: *mut AnyObject = msg_send![
                        class!(NSEvent),
                        otherEventWithType: SYSTEM_DEFINED,
                        location: objc2_foundation::NSPoint::new(0.0, 0.0),
                        modifierFlags: flags,
                        timestamp: 0.0_f64,
                        windowNumber: 0_isize,
                        context: std::ptr::null_mut::<AnyObject>(),
                        subtype: MEDIA_KEY,
                        data1: data1,
                        data2: -1_isize
                    ];
                    let Some(event) = event.as_ref() else { return };
                    let cg: *mut c_void = msg_send![event, CGEvent];
                    if !cg.is_null() {
                        CGEventPost(0, cg);
                    }
                }
            });
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventPost(tap: u32, event: *mut c_void);
    }
}

#[cfg(not(target_os = "macos"))]
mod mac {
    pub fn media_playing() -> bool {
        false
    }
    pub const PLAY: isize = 16;
    pub const NEXT: isize = 17;
    pub const PREVIOUS: isize = 18;
    pub fn press(_key: isize) {}
    pub fn player_app() -> Option<String> {
        None
    }
    pub fn player() -> Option<bool> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{answer, is_media};

    #[test]
    fn presses_nothing_without_a_player() {
        assert_eq!(answer("playing\n"), Some(true));
        assert_eq!(answer("paused\n"), Some(false));
        assert_eq!(answer("none\n"), None);
        assert_eq!(answer(""), None);
    }

    #[test]
    fn media_apps_and_their_helpers_but_not_calls() {
        assert!(is_media("com.brave.Browser"));
        assert!(is_media("com.brave.Browser.helper"));
        assert!(is_media("com.spotify.client"));
        assert!(!is_media("com.brave.BrowserX"));
        assert!(!is_media("com.microsoft.teams2"));
        assert!(!is_media("us.zoom.xos"));
        assert!(!is_media(""));
    }
}
