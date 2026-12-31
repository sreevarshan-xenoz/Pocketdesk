//! This computer's own alerts for its phones: its battery running low and
//! a disk almost full, sent as `pocketdesk done`'s alerts are, so a phone
//! shows them with no session open. Each phone is told once, and one that
//! connects later while it is still so is told then.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use pocketdesk_core::protocol::kdeconnect::DeviceSender;
use tokio::task::JoinSet;

use crate::system_state::Disk;

/// How often the battery is read; the disks each [`DISKS_EVERY`]th time.
const EVERY: Duration = Duration::from_secs(60);
const DISKS_EVERY: u32 = 10;

/// The charge at which the battery is low, then nearly empty, and the one
/// it must be above to be told of again: a phone's own are watched so too.
const LOW_AT: u8 = 15;
const EMPTY_AT: u8 = 5;
const LOW_AGAIN_ABOVE: u8 = 20;

/// Disks smaller than this are start-up partitions, full by design.
const SMALLEST_DISK: u64 = 2_000_000_000;
/// Less than a tenth free is almost full, but never more than this.
const MOST_ROOM_TO_WANT: u64 = 5_000_000_000;

/// What is told of, each once a phone.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Matter {
    Low,
    Empty,
    Disk(String),
}

/// One alert to send to one phone.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Say {
    matter: Matter,
    phone: String,
    title: String,
    text: String,
}

/// What holds now, and which phones know.
#[derive(Default)]
struct Watch {
    /// Each with its words: the title without the computer's name, and the
    /// text.
    now: HashMap<Matter, (String, String)>,
    told: HashSet<(Matter, String)>,
}

impl Watch {
    fn over(&mut self, matter: &Matter) {
        self.now.remove(matter);
        self.told.retain(|(told, _)| told != matter);
    }

    /// The battery as read: `None` where there is none, or it was not read.
    fn battery(&mut self, battery: Option<(u8, bool)>) {
        let Some((charge, charging)) = battery else {
            return;
        };
        if charge > LOW_AGAIN_ABOVE {
            self.over(&Matter::Low);
            self.over(&Matter::Empty);
            return;
        }
        let text = format!("{charge} % left, and it is not charging.");
        for (matter, at, title) in [
            (Matter::Low, LOW_AT, "Battery low"),
            (Matter::Empty, EMPTY_AT, "Battery nearly empty"),
        ] {
            // Charging, it is no news, but not forgotten: a loose plug
            // would tell again each time.
            if charging || charge > at {
                self.now.remove(&matter);
            } else {
                self.now.insert(matter, (title.to_string(), text.clone()));
            }
        }
        if self.now.contains_key(&Matter::Empty) {
            self.now.remove(&Matter::Low);
        }
    }

    /// The disks as read; none is a reading that failed.
    fn disks(&mut self, disks: &[Disk]) {
        if disks.is_empty() {
            return;
        }
        // One that is gone, and is another when it comes back.
        let there = |m: &Matter| match m {
            Matter::Disk(name) => disks.iter().any(|d| d.name == *name),
            Matter::Low | Matter::Empty => true,
        };
        self.now.retain(|matter, _| there(matter));
        self.told.retain(|(matter, _)| there(matter));
        for disk in disks {
            let matter = Matter::Disk(disk.name.clone());
            let limit = (disk.total / 10).min(MOST_ROOM_TO_WANT);
            if disk.total < SMALLEST_DISK || disk.read_only {
                self.now.remove(&matter);
                continue;
            }
            if disk.free < limit {
                self.now.insert(
                    matter,
                    (
                        format!("Disk {} almost full", disk.name),
                        format!("{} free of {}.", size(disk.free), size(disk.total)),
                    ),
                );
            } else if disk.free >= limit + limit / 4 {
                // Some room again, not the edge: told anew the next time.
                self.over(&matter);
            } else {
                self.now.remove(&matter);
            }
        }
    }

    /// What to send to `phones` now, on `computer`: each matter once.
    fn say(&mut self, phones: &[String], computer: &str) -> Vec<Say> {
        let mut say = Vec::new();
        for (matter, (title, text)) in &self.now {
            for phone in phones {
                if self.told.insert((matter.clone(), phone.clone())) {
                    say.push(Say {
                        matter: matter.clone(),
                        phone: phone.clone(),
                        title: format!("{title} on {computer}"),
                        text: text.clone(),
                    });
                }
            }
        }
        say
    }

    /// `said` did not reach its phone: the next round says it again.
    fn unsaid(&mut self, said: &Say) {
        self.told.remove(&(said.matter.clone(), said.phone.clone()));
    }
}

/// `bytes` as a person reads them, in the decimal units disks are sold in.
fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000_000 => format!("{} MB", bytes / 1_000_000),
        1_000_000_000..10_000_000_000 => format!("{:.1} GB", bytes as f64 / 1e9),
        10_000_000_000..1_000_000_000_000 => format!("{:.0} GB", bytes as f64 / 1e9),
        _ => format!("{:.1} TB", bytes as f64 / 1e12),
    }
}

/// Watch this computer and tell its phones, for the server's life.
pub async fn run() {
    let mut tick = tokio::time::interval(EVERY);
    // One look after a sleep, not one for each minute slept.
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut watch = Watch::default();
    let mut sends = JoinSet::new();
    let mut round = 0u32;
    loop {
        tick.tick().await;
        while let Some(done) = sends.try_join_next() {
            if let Ok(Some(say)) = done {
                watch.unsaid(&say);
            }
        }
        if !crate::events::current_config().computer_alerts {
            // Turned on again, it starts afresh, the disks too.
            watch = Watch::default();
            round = 0;
            continue;
        }
        watch.battery(crate::plugins::battery::read_battery().await);
        if round.is_multiple_of(DISKS_EVERY)
            && let Ok(disks) = tokio::task::spawn_blocking(crate::system_state::disks).await
        {
            watch.disks(&disks);
        }
        round = round.wrapping_add(1);
        if watch.now.is_empty() {
            continue;
        }
        tell(&mut watch, &mut sends).await;
    }
}

/// Send what the connected phones do not know yet. Each goes on a task of its
/// own, so a phone that has stopped reading holds up no other and not the
/// watch; the task gives back what did not reach its phone.
async fn tell(watch: &mut Watch, sends: &mut JoinSet<Option<Say>>) {
    let clients = crate::state::clone_clients().await;
    let mut phones: Vec<String> = clients.iter().map(|c| c.device_id().to_string()).collect();
    phones.sort();
    phones.dedup();
    let own = crate::kde::host_identity();
    for say in watch.say(&phones, &own.device_name) {
        let shown = crate::alerts::forwarded(&say.title, &say.text);
        let Ok(packet) = shown.to_packet(&own.device_id) else {
            continue;
        };
        let of_phone = |c: &&Arc<dyn DeviceSender>| c.device_id() == say.phone;
        let to: Vec<_> = clients.iter().filter(of_phone).cloned().collect();
        sends.spawn(async move {
            let mut reached = false;
            for client in to {
                reached |= client.send_packet(&packet).await.is_ok();
            }
            if reached {
                tracing::info!(title = %say.title, "Told a phone about this computer");
            }
            (!reached).then_some(say)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(name: &str, free: u64, total: u64) -> Disk {
        Disk {
            name: name.to_string(),
            used: total - free,
            free,
            total,
            read_only: false,
        }
    }

    fn titles(watch: &mut Watch, phones: &[&str]) -> Vec<String> {
        let phones: Vec<String> = phones.iter().map(|p| p.to_string()).collect();
        let mut titles: Vec<String> = watch
            .say(&phones, "desk")
            .into_iter()
            .map(|say| format!("{}: {}", say.phone, say.title))
            .collect();
        titles.sort();
        titles
    }

    #[test]
    fn a_low_battery_is_told_once_and_again_when_nearly_empty() {
        let mut watch = Watch::default();
        watch.battery(Some((16, false)));
        assert!(titles(&mut watch, &["a"]).is_empty());
        watch.battery(Some((15, false)));
        assert_eq!(titles(&mut watch, &["a"]), ["a: Battery low on desk"]);
        watch.battery(Some((14, false)));
        assert!(titles(&mut watch, &["a"]).is_empty());
        watch.battery(Some((5, false)));
        assert_eq!(
            titles(&mut watch, &["a"]),
            ["a: Battery nearly empty on desk"]
        );
        watch.battery(Some((4, false)));
        assert!(titles(&mut watch, &["a"]).is_empty());
    }

    #[test]
    fn a_loose_plug_does_not_tell_again_and_a_charge_does() {
        let mut watch = Watch::default();
        watch.battery(Some((12, false)));
        assert_eq!(titles(&mut watch, &["a"]).len(), 1);
        watch.battery(Some((12, true)));
        assert!(titles(&mut watch, &["a", "b"]).is_empty());
        watch.battery(Some((12, false)));
        assert!(titles(&mut watch, &["a"]).is_empty());
        watch.battery(Some((60, true)));
        watch.battery(Some((15, false)));
        assert_eq!(titles(&mut watch, &["a"]).len(), 1);
    }

    #[test]
    fn a_phone_that_comes_later_is_told_while_it_is_still_so() {
        let mut watch = Watch::default();
        watch.battery(Some((10, false)));
        assert!(titles(&mut watch, &[]).is_empty());
        assert_eq!(titles(&mut watch, &["a"]).len(), 1);
        assert_eq!(titles(&mut watch, &["a", "b"]), ["b: Battery low on desk"]);
        // Not read this once: as it was.
        watch.battery(None);
        assert_eq!(titles(&mut watch, &["c"]).len(), 1);
    }

    #[test]
    fn one_that_did_not_arrive_is_said_again() {
        let mut watch = Watch::default();
        watch.battery(Some((10, false)));
        let said = watch.say(&["a".to_string()], "desk").remove(0);
        assert_eq!(said.text, "10 % left, and it is not charging.");
        watch.unsaid(&said);
        assert_eq!(titles(&mut watch, &["a"]).len(), 1);
    }

    #[test]
    fn a_disk_is_told_of_once_until_it_has_room_again() {
        const GB: u64 = 1_000_000_000;
        let mut watch = Watch::default();
        watch.disks(&[disk("C:", 6 * GB, 500 * GB), disk("D:", GB, 8 * GB)]);
        assert!(titles(&mut watch, &["a"]).is_empty());
        watch.disks(&[disk("C:", 4 * GB, 500 * GB), disk("D:", GB / 2, 8 * GB)]);
        assert_eq!(
            titles(&mut watch, &["a"]),
            [
                "a: Disk C: almost full on desk",
                "a: Disk D: almost full on desk"
            ]
        );
        // On the edge, up and down: not again.
        watch.disks(&[disk("C:", 5 * GB + 1, 500 * GB)]);
        watch.disks(&[disk("C:", 4 * GB, 500 * GB)]);
        assert!(titles(&mut watch, &["a"]).is_empty());
        watch.disks(&[disk("C:", 50 * GB, 500 * GB)]);
        watch.disks(&[disk("C:", 4 * GB, 500 * GB)]);
        assert_eq!(titles(&mut watch, &["a"]).len(), 1);
    }

    #[test]
    fn a_disk_that_was_taken_out_is_told_of_anew() {
        const GB: u64 = 1_000_000_000;
        let mut watch = Watch::default();
        let c = || disk("C:", 100 * GB, 500 * GB);
        watch.disks(&[c(), disk("E:", 4 * GB, 500 * GB)]);
        assert_eq!(titles(&mut watch, &["a"]).len(), 1);
        // A little room, which is not over yet; then gone, and back.
        watch.disks(&[c(), disk("E:", 5 * GB + 1, 500 * GB)]);
        watch.disks(&[c()]);
        watch.disks(&[c(), disk("E:", 4 * GB, 500 * GB)]);
        assert_eq!(titles(&mut watch, &["a"]).len(), 1);
    }

    #[test]
    fn a_disk_that_turned_read_only_is_told_to_nobody_more() {
        const GB: u64 = 1_000_000_000;
        let mut watch = Watch::default();
        let mut full = disk("/data", 4 * GB, 500 * GB);
        watch.disks(std::slice::from_ref(&full));
        assert_eq!(titles(&mut watch, &["a"]).len(), 1);
        full.read_only = true;
        watch.disks(&[full]);
        assert!(titles(&mut watch, &["a", "b"]).is_empty());
    }

    #[test]
    fn partitions_full_by_design_are_left_out() {
        let mut watch = Watch::default();
        let mut image = disk("/usr", 0, 6_000_000_000);
        image.read_only = true;
        watch.disks(&[disk("/boot/efi", 1_000_000, 500_000_000), image]);
        assert!(titles(&mut watch, &["a"]).is_empty());
    }

    #[test]
    fn sizes_read_as_a_person_says_them() {
        assert_eq!(size(740_000_000), "740 MB");
        assert_eq!(size(3_140_000_000), "3.1 GB");
        assert_eq!(size(512_000_000_000), "512 GB");
        assert_eq!(size(2_000_000_000_000), "2.0 TB");
    }
}
