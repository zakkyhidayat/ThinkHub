//! Battery edits that stay on the page until the user presses Apply. Mirrors the Qt app's staging so
//! both frontends send the same commands.
use serde_json::json;

/// Minimum distance between the resume point and the stop point, in percent.
pub const MIN_GAP: u8 = 5;

/// A staged charge-limit change. `from` is what the laptop reported when the edit was made.
#[derive(Clone, Debug, PartialEq)]
pub struct Range {
    pub battery: String,
    pub from: (u8, u8),
    pub start: u8,
    pub end: u8,
}

/// A staged charging-mode change.
#[derive(Clone, Debug, PartialEq)]
pub struct Mode {
    pub battery: String,
    pub from: String,
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Pending {
    pub range: Option<Range>,
    pub mode: Option<Mode>,
}

/// One CLI command to run, with the sentence shown in the confirmation.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub args: Vec<String>,
    pub summary: String,
}

impl Pending {
    pub fn is_dirty(&self) -> bool {
        self.range.is_some() || self.mode.is_some()
    }
}

/// Keeps the handles in range: resume at most 95%, stop at least `MIN_GAP` above it, stop at most 100%.
pub fn clamp(start: u8, end: u8) -> (u8, u8) {
    let end = end.clamp(MIN_GAP, 100);
    let start = start.min(end.saturating_sub(MIN_GAP)).min(95);
    (start, end)
}

/// Stages a charge-limit change, or clears it when it matches what the laptop reports.
pub fn stage_range(p: &mut Pending, battery: &str, from: (u8, u8), start: u8, end: u8) {
    let (start, end) = clamp(start, end);
    p.range = if (start, end) == from {
        None
    } else {
        Some(Range {
            battery: battery.into(),
            from,
            start,
            end,
        })
    };
}

/// Stages a charging-mode change, or clears it when it matches the current mode.
pub fn stage_mode(p: &mut Pending, battery: &str, current: &str, value: &str) {
    p.mode = if value == current {
        None
    } else {
        Some(Mode {
            battery: battery.into(),
            from: crate::plain::charge_mode_label(current),
            value: value.into(),
            label: crate::plain::charge_mode_label(value),
        })
    };
}

/// The commands for the staged edits: charge limit first, then charging mode.
pub fn plan(p: &Pending) -> Vec<Step> {
    let mut steps = vec![];
    if let Some(r) = &p.range {
        steps.push(Step {
            args: vec![
                "apply".into(),
                json!({"kind": "battery_thresholds", "battery": r.battery, "start": r.start, "end": r.end}).to_string(),
            ],
            summary: format!(
                "Charge limit: start below {}%, stop at {}% → start below {}%, stop at {}%",
                r.from.0, r.from.1, r.start, r.end
            ),
        });
    }
    if let Some(m) = &p.mode {
        steps.push(Step {
            args: vec![
                "apply".into(),
                json!({"kind": "battery_charge_mode", "battery": m.battery, "mode": m.value})
                    .to_string(),
            ],
            summary: format!("Charging mode: {} → {}", m.from, m.label),
        });
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_keeps_the_gap_and_the_limits() {
        assert_eq!(clamp(70, 72), (67, 72));
        assert_eq!(clamp(99, 100), (95, 100));
        assert_eq!(clamp(0, 0), (0, 5));
        assert_eq!(clamp(0, 100), (0, 100));
    }

    #[test]
    fn unchanged_edits_are_not_staged() {
        let mut p = Pending::default();
        stage_range(&mut p, "BAT0", (50, 100), 50, 100);
        assert!(!p.is_dirty());
        stage_range(&mut p, "BAT0", (50, 100), 75, 80);
        assert!(p.is_dirty());
        stage_range(&mut p, "BAT0", (50, 100), 50, 100);
        assert!(!p.is_dirty());
    }

    #[test]
    fn plan_lists_threshold_then_mode_commands() {
        let mut p = Pending::default();
        stage_range(&mut p, "BAT0", (50, 100), 75, 80);
        stage_mode(&mut p, "BAT0", "auto", "inhibit-charge");
        let steps = plan(&p);
        assert_eq!(steps.len(), 2);
        assert!(steps[0].args[1].contains("\"start\":75"));
        assert!(steps[1].args[1].contains("inhibit-charge"));
        assert!(steps[1].summary.contains("Paused while plugged in"));
    }
}
