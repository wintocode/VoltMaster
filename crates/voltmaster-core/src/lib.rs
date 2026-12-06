//! Host-independent pitch measurement and calibration of a monophonic oscillator.
mod acquisition;
pub mod calibration;
pub mod capture;
pub mod correction;
pub mod discovery;
#[path = "calibration/note_solver.rs"]
pub mod note_solver;
pub mod performance;
mod pitch;
mod spectrum;

pub use pitch::{Hertz, PitchDetector, PitchIssue, PitchObservation};

pub use acquisition::{Acquisition, AcquisitionFailure, AcquisitionStatus, Measurement};
