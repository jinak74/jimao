use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::cpal::{Device, DeviceId, StreamError};

const RETRY_MS: u64 = 2_000;

const TARGET_CHECK_MS: u64 = 1_000;

pub(crate) fn parse_choice(saved: &str) -> Option<DeviceId> {
    let saved = saved.trim();
    if saved.is_empty() {
        return None;
    }
    saved.parse().ok()
}

fn target_device(choice: Option<&DeviceId>) -> Option<Device> {
    let host = rodio::cpal::default_host();
    choice
        .and_then(|id| host.device_by_id(id))
        .or_else(|| host.default_output_device())
}

fn target_id(choice: Option<&DeviceId>) -> Option<DeviceId> {
    target_device(choice).and_then(|device| device.id().ok())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OutputDevice {

    pub(crate) id: String,

    pub(crate) name: String,

    pub(crate) short: String,
}

fn output_device(device: &Device) -> Option<OutputDevice> {
    let id = device.id().ok()?.to_string();
    let (name, short) = device.description().map_or_else(
        |_| (id.clone(), id.clone()),
        |description| {
            let short = description.name();
            let name = description
                .extended()
                .first()
                .filter(|full| full.starts_with(short))
                .map_or(short, String::as_str);
            (name.to_string(), short.to_string())
        },
    );
    Some(OutputDevice { id, name, short })
}

pub(crate) fn list_outputs() -> (Vec<OutputDevice>, Option<OutputDevice>) {
    let host = rodio::cpal::default_host();
    let devices = host
        .output_devices()
        .map(|devices| {
            devices
                .filter_map(|device| output_device(&device))
                .collect()
        })
        .unwrap_or_default();
    let default = host
        .default_output_device()
        .and_then(|device| output_device(&device));
    (devices, default)
}

#[derive(Debug, Default)]
pub(crate) struct OutputHealth {
    lost: Arc<AtomicBool>,
    next_try_ms: u64,

    choice: Option<DeviceId>,

    opened_on: Option<DeviceId>,
    next_target_check_ms: u64,
}

impl OutputHealth {

    pub(crate) fn for_choice(choice: Option<DeviceId>) -> (Self, Option<Device>) {
        let device = target_device(choice.as_ref());
        let health = Self {
            opened_on: device.as_ref().and_then(|device| device.id().ok()),
            choice,
            ..Self::default()
        };
        (health, device)
    }

    pub(crate) fn choice(&self) -> Option<DeviceId> {
        self.choice.clone()
    }

    pub(crate) fn set_choice(&mut self, choice: Option<DeviceId>) {
        if self.choice != choice {
            self.choice = choice;
            self.next_target_check_ms = 0;
            self.next_try_ms = 0;
        }
    }

    pub(crate) fn callback(
        &self,
        output: &'static str,
    ) -> impl FnMut(StreamError) + Send + Clone + 'static {
        let lost = Arc::clone(&self.lost);
        move |error| {
            if !matches!(
                error,
                StreamError::DeviceNotAvailable | StreamError::StreamInvalidated
            ) {
                return;
            }
            if !lost.swap(true, Ordering::Relaxed) {
                log::error!("{output} output lost: {error}");
            }
        }
    }

    pub(crate) fn reopen_due(&mut self, now_ms: u64) -> bool {
        let choice = self.choice.clone();
        self.reopen_due_with(now_ms, || target_id(choice.as_ref()))
    }

    fn reopen_due_with(&mut self, now_ms: u64, target: impl FnOnce() -> Option<DeviceId>) -> bool {
        if now_ms < self.next_try_ms {
            return false;
        }
        if self.lost.load(Ordering::Relaxed) {
            self.next_try_ms = now_ms.saturating_add(RETRY_MS);
            return true;
        }
        if self.opened_on.is_none() || now_ms < self.next_target_check_ms {
            return false;
        }
        self.next_target_check_ms = now_ms.saturating_add(TARGET_CHECK_MS);
        let moved = target().is_some_and(|id| Some(&id) != self.opened_on.as_ref());
        if moved {

            self.next_try_ms = now_ms.saturating_add(RETRY_MS);
        }
        moved
    }
}

#[cfg(all(test, tests_audio))]
mod tests {
    use super::*;

    #[test]
    fn a_lost_device_asks_for_a_reopen_once_per_retry_period() {
        let mut health = OutputHealth::default();
        let mut report = health.callback("Test");
        report(StreamError::BufferUnderrun);
        assert!(!health.reopen_due(10), "an underrun is not a lost device");
        report(StreamError::DeviceNotAvailable);
        assert!(health.reopen_due(10));
        assert!(!health.reopen_due(10 + RETRY_MS - 1));
        assert!(health.reopen_due(10 + RETRY_MS));
    }

    #[test]
    fn a_changed_system_default_asks_for_a_reopen() {
        let host = rodio::cpal::default_host().id();
        let id = |name: &str| DeviceId(host, name.into());
        let mut health = OutputHealth {
            opened_on: Some(id("speakers")),
            ..OutputHealth::default()
        };
        assert!(!health.reopen_due_with(0, || Some(id("speakers"))));

        assert!(!health.reopen_due_with(TARGET_CHECK_MS - 1, || Some(id("headset"))));
        assert!(health.reopen_due_with(TARGET_CHECK_MS, || Some(id("headset"))));

        assert!(!health.reopen_due_with(TARGET_CHECK_MS + RETRY_MS, || None));
    }

    #[test]
    fn a_picked_device_is_compared_at_once() {
        let host = rodio::cpal::default_host().id();
        let id = |name: &str| DeviceId(host, name.into());
        let mut health = OutputHealth {
            opened_on: Some(id("speakers")),
            ..OutputHealth::default()
        };
        assert!(!health.reopen_due_with(0, || Some(id("speakers"))));
        health.set_choice(Some(id("headset")));
        assert!(health.reopen_due_with(1, || Some(id("headset"))));
        assert_eq!(parse_choice("  "), None);
        assert_eq!(parse_choice("not a device id"), None);
    }
}
