//! Plain-language wording shared by the GTK pages. Mirrors the Qt app so both frontends say the same
//! things. Unknown identifiers fall back to the raw value rather than a guess.
use serde_json::Value;

pub const NOT_DETECTED: &str = "Not detected on this laptop";

/// Friendly name for a power profile id.
pub fn mode_name(id: &str) -> String {
    match id {
        "power-saver" => "Power saver".into(),
        "balanced" => "Balanced".into(),
        "performance" => "Performance".into(),
        other => other.into(),
    }
}

/// Friendly name for a kernel charging mode.
pub fn charge_mode_label(mode: &str) -> String {
    match mode {
        "auto" => "Normal".into(),
        "inhibit-charge" => "Paused while plugged in".into(),
        "force-discharge" => "Using battery power".into(),
        other => other.into(),
    }
}

/// Friendly name for a power-service tool, or None for units we do not know about.
pub fn tool_name(unit: &str) -> Option<&'static str> {
    Some(match unit {
        "tlp.service" => "TLP (battery saving tool)",
        "power-profiles-daemon.service" => "Power Profiles service (used by ThinkHub)",
        "tuned.service" => "tuned (performance tool)",
        "thinkfan.service" => "thinkfan (fan control tool)",
        "fancontrol.service" => "fancontrol (fan control tool)",
        "auto-cpufreq.service" => "auto-cpufreq (CPU power tool)",
        "vantaged.service" => "Lenovo Vantage (Linux service)",
        "nbfc_service.service" => "NBFC (fan control tool)",
        _ => return None,
    })
}

/// Whether a power tool is running, not installed, or simply stopped.
pub fn tool_state(state: &str) -> &'static str {
    match state {
        "active" => "Running",
        "not-installed" => "Not installed",
        _ => "Not running",
    }
}

/// Friendly name for a temperature or fan sensor reported by the backend.
pub fn sensor_name(driver: &str, label: &str) -> String {
    if driver == "coretemp" && label.starts_with("Package") {
        return "Processor (overall)".into();
    }
    if driver == "coretemp" {
        if let Some(n) = label
            .strip_prefix("Core ")
            .and_then(|n| n.parse::<u32>().ok())
        {
            return format!("Processor core {}", n + 1);
        }
    }
    match (driver, label) {
        ("nvme", _) => "SSD (storage)".into(),
        ("iwlwifi_1", _) => "Wi-Fi card".into(),
        ("acpitz", _) => "Motherboard".into(),
        ("thinkpad", "CPU") => "Processor (ThinkPad sensor)".into(),
        ("thinkpad", l)
            if l.starts_with("temp")
                && l[4..].chars().all(|c| c.is_ascii_digit())
                && l.len() > 4 =>
        {
            format!("ThinkPad temperature sensor {}", &l[4..])
        }
        _ => format!("{driver} · {label}"),
    }
}

/// Friendly name and plain help for a detected feature id such as `battery-thresholds:BAT0`.
pub fn feature(id: &str) -> (&'static str, &'static str) {
    let key = id.split(':').next().unwrap_or(id);
    match key {
        "battery-thresholds" => (
            "Battery charge limits",
            "Lets you limit how far the battery charges, which slows wear.",
        ),
        "battery-charge-mode" => (
            "Pause charging",
            "Lets you pause charging while the charger is connected.",
        ),
        "brightness" => (
            "Screen or keyboard brightness",
            "Lets you adjust screen or keyboard brightness.",
        ),
        "platform-profile" => ("Performance mode", "Lets you choose a performance mode."),
        "manual-fan-control" => (
            "Manual fan control",
            "Not offered yet. It needs more safety testing first.",
        ),
        "fan-auto" => (
            "Automatic fan control",
            "Lets the laptop's own firmware manage the fan again.",
        ),
        _ => ("", ""),
    }
}

/// Plain text for a battery's charging state.
pub fn charging_state(status: &str) -> String {
    match status.to_lowercase().as_str() {
        "charging" => "charging".into(),
        "discharging" => "on battery".into(),
        "full" => "full".into(),
        "not charging" => "not charging".into(),
        other => other.to_owned(),
    }
}

/// Plain wording for an error from the backend. Approval refusals get their own sentence.
pub fn friendly_error(error: &str) -> String {
    if error.contains("Not authorized") || error.contains("cancelled") {
        return "Administrator approval was not given, so nothing was changed.".into();
    }
    error.to_owned()
}

/// Status banner for the Home page.
#[derive(Debug, PartialEq)]
pub enum Level {
    Positive,
    Warning,
    Error,
}

pub struct Banner {
    pub level: Level,
    pub text: String,
}

/// Mirrors the Qt Home banner: an error for very hot or very low, a warning for worn batteries or a
/// warm processor, otherwise a summary of normal operation.
pub fn summary(v: &Value) -> Option<Banner> {
    v.get("hardware")?;
    let percent = v["hardware"]["battery_overview"]["percent"].as_f64();
    let cpu = cpu_temp(v);
    let external = v["hardware"]["power_sources"]
        .as_array()
        .is_some_and(|s| s.iter().any(|p| p["online"] == true));
    let health = v["hardware"]["batteries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["present"] == true)
        .filter_map(|b| b["health_percent"].as_f64())
        .fold(None, |min: Option<f64>, h| {
            Some(min.map_or(h, |m| m.min(h)))
        });

    if let Some(c) = cpu.filter(|c| *c >= 90.0) {
        return Some(Banner {
            level: Level::Error,
            text: format!("The processor is very hot ({} °C). Make sure the air vents are clear and the laptop is on a hard surface.", c.round()),
        });
    }
    if let Some(p) = percent.filter(|p| *p <= 15.0).filter(|_| !external) {
        return Some(Banner {
            level: Level::Error,
            text: format!("The battery is low ({}%). Connect the charger.", p.round()),
        });
    }
    let mut warnings = vec![];
    if let Some(h) = health.filter(|h| *h < 80.0) {
        warnings.push(format!(
            "the battery holds less charge than when it was new ({}% of original)",
            h.round()
        ));
    }
    if let Some(c) = cpu.filter(|c| *c >= 80.0) {
        warnings.push(format!(
            "the processor is warm ({} °C), which is normal under heavy work",
            c.round()
        ));
    }
    if !warnings.is_empty() {
        return Some(Banner {
            level: Level::Warning,
            text: format!("Your ThinkPad is working, but {}.", warnings.join(", and ")),
        });
    }
    let mut parts = vec![match percent {
        Some(p) => format!("battery {}%", p.round()),
        None => "battery level unknown".into(),
    }];
    parts.push(
        if external {
            "charging from power"
        } else {
            "running on battery"
        }
        .into(),
    );
    if let Some(c) = cpu {
        parts.push(format!("processor at {} °C", c.round()));
    }
    Some(Banner {
        level: Level::Positive,
        text: format!("Everything looks normal: {}.", parts.join(", ")),
    })
}

fn cpu_temp(v: &Value) -> Option<f64> {
    let sensors = v["hardware"]["sensors"].as_array()?;
    sensors
        .iter()
        .find(|s| {
            s["driver"] == "coretemp"
                && s["label"]
                    .as_str()
                    .is_some_and(|l| l.starts_with("Package"))
        })
        .or_else(|| sensors.iter().find(|s| s["label"] == "CPU"))
        .and_then(|s| s["value"].as_f64())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_fall_back_to_raw_values() {
        assert_eq!(mode_name("weird"), "weird");
        assert_eq!(charge_mode_label("auto"), "Normal");
        assert_eq!(tool_name("unknown.service"), None);
        assert_eq!(tool_state("not-installed"), "Not installed");
    }

    #[test]
    fn sensors_get_plain_names() {
        assert_eq!(
            sensor_name("coretemp", "Package id 0"),
            "Processor (overall)"
        );
        assert_eq!(sensor_name("coretemp", "Core 0"), "Processor core 1");
        assert_eq!(
            sensor_name("thinkpad", "temp3"),
            "ThinkPad temperature sensor 3"
        );
        assert_eq!(sensor_name("thinkpad", "tempx"), "thinkpad · tempx");
    }

    #[test]
    fn banner_reports_hot_low_and_worn_batteries() {
        let hot = json!({"hardware": {"sensors": [{"driver": "coretemp", "label": "Package id 0", "value": 93.0}]}});
        assert!(matches!(summary(&hot).unwrap().level, Level::Error));
        let low = json!({"hardware": {"battery_overview": {"percent": 10.0}, "power_sources": [{"online": false}]}});
        assert!(matches!(summary(&low).unwrap().level, Level::Error));
        let worn = json!({"hardware": {"batteries": [{"present": true, "health_percent": 74.8}]}});
        assert!(matches!(summary(&worn).unwrap().level, Level::Warning));
        let ok = json!({"hardware": {"battery_overview": {"percent": 80.0}, "power_sources": [{"online": true}]}});
        assert!(matches!(summary(&ok).unwrap().level, Level::Positive));
    }

    #[test]
    fn approval_refusal_is_plain() {
        assert!(
            friendly_error("Error executing: Not authorized").starts_with("Administrator approval")
        );
    }
}
