//! Third-party Xbox 360 pads (USB 045e:028e clones) stay silent until they receive a vendor
//! control request, the same one Linux's xpad driver sends. Windows and Linux already send it;
//! macOS' own driver does not, so on a Mac this module sends it.

use std::collections::HashSet;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const VENDOR_ID: u16 = 0x045e;
pub const PRODUCT_ID: u16 = 0x028e;

/// bmRequestType 0xC1 (device-to-host, vendor, interface), bRequest 0x01, wValue 0x0100, 20 bytes.
fn send_init(device: &rusb::Device<rusb::GlobalContext>) -> Result<(), String> {
    let handle = device.open().map_err(|error| format!("open: {error}"))?;
    let mut buffer = [0u8; 20];
    let mut last_error = String::new();
    for _ in 0..5 {
        match handle.read_control(0xC1, 0x01, 0x0100, 0, &mut buffer, Duration::from_secs(1)) {
            Ok(_) => return Ok(()),
            Err(error) => {
                last_error = error.to_string();
                thread::sleep(Duration::from_millis(500));
            }
        }
    }
    Err(format!("control request: {last_error}"))
}

fn is_target(device: &rusb::Device<rusb::GlobalContext>) -> bool {
    device
        .device_descriptor()
        .is_ok_and(|d| d.vendor_id() == VENDOR_ID && d.product_id() == PRODUCT_ID)
}

/// Polling rate the pad declares on its USB interrupt-IN endpoint (Xbox 360-class interface),
/// for every such pad connected. This is what the host is asked to poll at.
pub fn declared_poll_hz() -> Vec<f32> {
    let Ok(devices) = rusb::devices() else {
        return Vec::new();
    };
    let mut rates = Vec::new();
    for device in devices.iter() {
        let Ok(config) = device.active_config_descriptor() else {
            continue;
        };
        let high_speed = matches!(
            device.speed(),
            rusb::Speed::High | rusb::Speed::Super | rusb::Speed::SuperPlus
        );
        for interface in config.interfaces() {
            for alt in interface.descriptors() {
                let xbox_class = alt.class_code() == 0xff && alt.sub_class_code() == 0x5d;
                let hid_gamepad = alt.class_code() == 0x03;
                if !(xbox_class || hid_gamepad) {
                    continue;
                }
                let endpoint = alt.endpoint_descriptors().find(|e| {
                    e.direction() == rusb::Direction::In
                        && e.transfer_type() == rusb::TransferType::Interrupt
                });
                if let Some(endpoint) = endpoint.filter(|e| e.interval() > 0) {
                    let interval = f32::from(endpoint.interval());
                    let seconds = if high_speed {
                        2f32.powf(interval - 1.0) * 0.000_125
                    } else {
                        interval / 1000.0
                    };
                    if xbox_class {
                        rates.push(1.0 / seconds);
                    }
                }
            }
        }
    }
    rates
}

/// Wakes every connected pad; returns how many answered.
pub fn wake_all() -> Result<usize, String> {
    let devices = rusb::devices().map_err(|error| error.to_string())?;
    let mut woken = 0;
    for device in devices.iter().filter(is_target) {
        send_init(&device)?;
        woken += 1;
    }
    Ok(woken)
}

fn log(message: &str) {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    println!("{seconds} {message}");
}

/// Polls USB every two seconds and wakes each newly plugged pad. Never returns.
pub fn daemon() -> ! {
    log("watching for Xbox 360 controllers");
    let mut known: HashSet<(u8, u8)> = HashSet::new();
    loop {
        let mut present = HashSet::new();
        if let Ok(devices) = rusb::devices() {
            for device in devices.iter().filter(is_target) {
                let key = (device.bus_number(), device.address());
                present.insert(key);
                if !known.contains(&key) {
                    thread::sleep(Duration::from_millis(1500)); // let the OS driver bind first
                    match send_init(&device) {
                        Ok(()) => log("controller initialized"),
                        Err(error) => log(&format!("init failed: {error}")),
                    }
                }
            }
        }
        known = present;
        thread::sleep(Duration::from_secs(2));
    }
}
