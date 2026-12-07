//! Read-only ThinkPad-specific switches exposed by the thinkpad_acpi driver.
//! Values are reported raw. Their meaning is not documented here, so the UI must not guess it.
use crate::probe::read;
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Serialize, Default, PartialEq)]
pub struct Features {
    pub driver_loaded: bool,
    /// Raw kernel value, e.g. "0" or "1". None when the attribute is missing.
    pub palm_sensor: Option<String>,
    pub double_tap: Option<String>,
    pub bluetooth_enable: Option<String>,
    pub lap_mode: Option<String>,
}

pub fn features(sys: &Path) -> Features {
    let base = sys.join("devices/platform/thinkpad_acpi");
    Features {
        driver_loaded: base.is_dir(),
        palm_sensor: read(base.join("palmsensor")),
        double_tap: read(base.join("doubletap_enable")),
        bluetooth_enable: read(base.join("bluetooth_enable")),
        lap_mode: read(base.join("dytc_lapmode")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_raw_values_and_tolerates_missing_attributes() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("devices/platform/thinkpad_acpi");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("palmsensor"), "1\n").unwrap();
        let found = features(root.path());
        assert!(found.driver_loaded);
        assert_eq!(found.palm_sensor.as_deref(), Some("1"));
        assert_eq!(found.double_tap, None);
    }

    #[test]
    fn missing_driver_is_reported_not_guessed() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(features(root.path()), Features::default());
    }
}
