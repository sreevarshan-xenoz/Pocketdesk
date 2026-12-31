use pocketdesk_core::error::Result;
use pocketdesk_core::protocol::kdeconnect::{DeviceSender, NetworkPacket, Plugin};

#[derive(Debug)]
pub struct BatteryPlugin;

impl Default for BatteryPlugin {
    fn default() -> Self {
        Self
    }
}

impl BatteryPlugin {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait::async_trait]
impl Plugin for BatteryPlugin {
    fn name(&self) -> &'static str {
        "battery"
    }

    fn incoming_capabilities(&self) -> &'static [&'static str] {
        &["kdeconnect.battery.request"]
    }

    fn outgoing_capabilities(&self) -> &'static [&'static str] {
        &["kdeconnect.battery"]
    }

    async fn handle_packet(&self, packet: &NetworkPacket, sender: &dyn DeviceSender) -> Result<()> {
        if packet.packet_type.as_str() == "kdeconnect.battery.request" {
            let (charge, is_charging) = match read_battery().await {
                Some(state) => state,
                None => {
                    // No battery found — send explicit "no battery" response
                    let response =
                        NetworkPacket::new("kdeconnect.battery").with_body(serde_json::json!({
                            "currentCharge": 0,
                            "isCharging": false,
                            "noBattery": true,
                        }));
                    sender.send_packet(&response).await?;
                    return Ok(());
                }
            };
            let response = NetworkPacket::new("kdeconnect.battery").with_body(serde_json::json!({
                "currentCharge": charge,
                "isCharging": is_charging,
            }));
            sender.send_packet(&response).await?;
        }
        Ok(())
    }
}

/// `(charge %, charging)`, or `None` on a machine without a battery.
#[cfg(not(windows))]
pub(crate) async fn read_battery() -> Option<(u8, bool)> {
    // The firmware answers these reads, on some laptops slowly.
    tokio::task::spawn_blocking(|| read_supplies(std::path::Path::new("/sys/class/power_supply")))
        .await
        .ok()?
}

/// `(charge %, charging)`, or `None` on a machine without a battery.
#[cfg(windows)]
pub(crate) async fn read_battery() -> Option<(u8, bool)> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    battery_from_power_status(
        status.ACLineStatus,
        status.BatteryFlag,
        status.BatteryLifePercent,
    )
}

/// Interpret `SYSTEM_POWER_STATUS`: flag 128 means no battery, 255 (flag or
/// percent) means unknown; charging is the flag's bit 8, or mains power on a
/// battery that is not yet full (some firmware never sets the bit).
#[cfg(windows)]
fn battery_from_power_status(ac_line: u8, flag: u8, percent: u8) -> Option<(u8, bool)> {
    const NO_BATTERY: u8 = 128;
    const UNKNOWN: u8 = 255;
    const CHARGING: u8 = 8;
    if flag == UNKNOWN || flag & NO_BATTERY != 0 || percent == UNKNOWN {
        return None;
    }
    let charging = flag & CHARGING != 0 || (ac_line == 1 && percent < 100);
    Some((percent.min(100), charging))
}

/// One of the computer's batteries, as the kernel tells of it.
#[cfg(not(windows))]
struct Supply {
    /// Its own charge, in percent.
    percent: f64,
    /// What it holds when full, and whether that is in energy or in charge:
    /// two batteries can be weighed only in the same.
    full: Option<(f64, bool)>,
    status: String,
}

/// The batteries under `dir` (`/sys/class/power_supply`) as one: a laptop
/// with two is as full as both together. A mouse's or a pen's own battery
/// is listed there too (`scope` Device) and is not the computer's.
#[cfg(not(windows))]
fn read_supplies(dir: &std::path::Path) -> Option<(u8, bool)> {
    let mut batteries = Vec::new();
    let mut mains = false;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let read = |name: &str| {
            std::fs::read_to_string(entry.path().join(name))
                .ok()
                .map(|text| text.trim().to_string())
        };
        let number = |name: &str| read(name)?.parse::<f64>().ok();
        match read("type").as_deref() {
            Some("Battery") => {}
            Some("Mains" | "USB") => {
                mains |= read("online").is_some_and(|online| online != "0");
                continue;
            }
            _ => continue,
        }
        if read("scope").as_deref() == Some("Device") || read("present").as_deref() == Some("0") {
            continue;
        }
        let full = number("energy_full")
            .map(|full| (full, true))
            .or_else(|| number("charge_full").map(|full| (full, false)))
            .filter(|(full, _)| *full > 0.0);
        let now = full.and_then(|(full, energy)| {
            number(if energy { "energy_now" } else { "charge_now" }).map(|now| now / full * 100.0)
        });
        let Some(percent) = number("capacity").or(now) else {
            continue;
        };
        batteries.push(Supply {
            percent: percent.clamp(0.0, 100.0),
            full,
            status: read("status").unwrap_or_default(),
        });
    }
    let charge = together(&batteries)?;
    let any = |status: &str| batteries.iter().any(|b| b.status == status);
    // On mains and not full counts as charging, as on Windows: some
    // firmware says "Unknown", or holds the charge at a limit.
    let charging = any("Charging") || (mains && charge < 100 && !any("Discharging"));
    Some((charge, charging))
}

/// The charge of all the batteries together, each weighed by what it holds
/// when all say so in the same unit.
#[cfg(not(windows))]
fn together(batteries: &[Supply]) -> Option<u8> {
    let first = batteries.first()?;
    let unit = first.full.map(|(_, energy)| energy);
    let weighed = unit.is_some() && batteries.iter().all(|b| b.full.map(|(_, e)| e) == unit);
    let weight = |b: &Supply| match b.full {
        Some((full, _)) if weighed => full,
        _ => 1.0,
    };
    let whole: f64 = batteries.iter().map(weight).sum();
    let held: f64 = batteries.iter().map(|b| b.percent * weight(b)).sum();
    Some((held / whole).round().clamp(0.0, 100.0) as u8)
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    /// A `power_supply` folder with these supplies and their files.
    fn supplies(name: &str, all: &[(&str, &[(&str, &str)])]) -> Option<(u8, bool)> {
        let dir = std::env::temp_dir().join(format!("pd-supplies-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (supply, files) in all {
            std::fs::create_dir_all(dir.join(supply)).unwrap();
            for (file, text) in *files {
                std::fs::write(dir.join(supply).join(file), format!("{text}\n")).unwrap();
            }
        }
        let read = read_supplies(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        read
    }

    #[test]
    fn one_battery_is_its_own_charge() {
        let battery: &[(&str, &str)] = &[
            ("type", "Battery"),
            ("capacity", "42"),
            ("status", "Discharging"),
        ];
        assert_eq!(supplies("one", &[("BAT0", battery)]), Some((42, false)));
        // Whatever the firmware calls it.
        assert_eq!(supplies("named", &[("CMB0", battery)]), Some((42, false)));
    }

    #[test]
    fn two_batteries_count_together() {
        let two = [
            (
                "BAT0",
                &[
                    ("type", "Battery"),
                    ("capacity", "5"),
                    ("energy_full", "20000000"),
                    ("status", "Not charging"),
                ][..],
            ),
            (
                "BAT1",
                &[
                    ("type", "Battery"),
                    ("capacity", "95"),
                    ("energy_full", "60000000"),
                    ("status", "Discharging"),
                ][..],
            ),
        ];
        // The larger one counts for more: (5 x 20 + 95 x 60) / 80.
        assert_eq!(supplies("two", &two), Some((73, false)));
    }

    #[test]
    fn a_mouse_s_battery_is_not_the_computer_s() {
        let mouse: &[(&str, &str)] = &[
            ("type", "Battery"),
            ("scope", "Device"),
            ("capacity", "3"),
            ("status", "Discharging"),
        ];
        let mains: &[(&str, &str)] = &[("type", "Mains"), ("online", "1")];
        assert_eq!(
            supplies("mouse", &[("hidpp_battery_0", mouse), ("AC", mains)]),
            None
        );
        assert_eq!(supplies("none", &[]), None);
    }

    #[test]
    fn on_mains_and_not_full_is_charging() {
        let battery = |status: &'static str, capacity: &'static str| {
            [
                ("type", "Battery"),
                ("capacity", capacity),
                ("status", status),
            ]
        };
        let on: &[(&str, &str)] = &[("type", "Mains"), ("online", "1")];
        let off: &[(&str, &str)] = &[("type", "Mains"), ("online", "0")];
        let read = |name, battery: &[(&str, &str)], mains| {
            supplies(name, &[("BAT0", battery), ("AC", mains)])
        };
        assert_eq!(
            read("charging", &battery("Charging", "10"), on),
            Some((10, true))
        );
        assert_eq!(
            read("unknown", &battery("Unknown", "10"), on),
            Some((10, true))
        );
        assert_eq!(
            read("full", &battery("Full", "100"), on),
            Some((100, false))
        );
        assert_eq!(
            read("off", &battery("Unknown", "10"), off),
            Some((10, false))
        );
        // A weak charger: plugged in, and running down all the same.
        assert_eq!(
            read("weak", &battery("Discharging", "10"), on),
            Some((10, false))
        );
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn power_status_maps_to_charge_and_charging() {
        assert_eq!(battery_from_power_status(0, 1, 87), Some((87, false)));
        assert_eq!(battery_from_power_status(1, 8, 40), Some((40, true)));
        // On mains, not full, firmware without the charging bit.
        assert_eq!(battery_from_power_status(1, 1, 99), Some((99, true)));
        assert_eq!(battery_from_power_status(1, 1, 100), Some((100, false)));
    }

    #[test]
    fn desktops_and_unknown_states_report_no_battery() {
        assert_eq!(battery_from_power_status(1, 128, 255), None);
        assert_eq!(battery_from_power_status(255, 255, 255), None);
        assert_eq!(battery_from_power_status(1, 2, 255), None);
    }

    /// Live, read-only: this laptop reports a battery.
    #[tokio::test]
    #[ignore = "reads this machine's battery"]
    async fn this_machine_reports_its_battery() {
        let (charge, _charging) = read_battery().await.expect("a battery");
        assert!(charge <= 100);
    }
}
