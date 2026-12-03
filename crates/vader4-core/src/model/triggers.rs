use serde::{Deserialize, Serialize};

use super::sticks::CurvePoint;
use super::validate_curve;
use crate::{Error, Result};

/// Trigger actuation mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerMode {
    Analog,
    HairTrigger,
}

/// Trigger vibration motor mode (Vader 4 Pro impulse triggers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerVibrationMode {
    Off,
    SyncGrip,
    Independent,
}

/// Tuning parameters for one analog trigger (LT or RT).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerConfig {
    pub mode: TriggerMode,
    pub inner_deadzone: u8,
    pub outer_deadzone: u8,
    pub hair_trigger_point: u8,
    pub vibration_mode: TriggerVibrationMode,
    pub vibration_strength: u8,
    pub curve: Vec<CurvePoint>,
}

impl Default for TriggerConfig {
    fn default() -> Self {
        Self {
            mode: TriggerMode::Analog,
            inner_deadzone: 2,
            outer_deadzone: 100,
            hair_trigger_point: 15,
            vibration_mode: TriggerVibrationMode::Off,
            vibration_strength: 0,
            curve: vec![
                CurvePoint { x: 0, y: 0 },
                CurvePoint { x: 50, y: 50 },
                CurvePoint { x: 100, y: 100 },
            ],
        }
    }
}

impl TriggerConfig {
    pub fn validate(&self, side: &str) -> Result<()> {
        if self.inner_deadzone >= self.outer_deadzone || self.outer_deadzone > 100 {
            return Err(Error::Validation(format!(
                "{side} trigger deadzone range ({}..={}) is invalid",
                self.inner_deadzone, self.outer_deadzone
            )));
        }
        if !(1..=100).contains(&self.hair_trigger_point) {
            return Err(Error::Validation(format!(
                "{side} trigger hair_trigger_point {} must be 1..=100",
                self.hair_trigger_point
            )));
        }
        if self.vibration_strength > 100 {
            return Err(Error::Validation(format!(
                "{side} trigger vibration_strength {} exceeds 100",
                self.vibration_strength
            )));
        }
        validate_curve(&format!("{side} trigger"), &self.curve)
    }
}

/// Left & right trigger configurations.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggersConfig {
    pub left: TriggerConfig,
    pub right: TriggerConfig,
}

impl TriggersConfig {
    pub fn validate(&self) -> Result<()> {
        self.left.validate("left")?;
        self.right.validate("right")?;
        Ok(())
    }
}
