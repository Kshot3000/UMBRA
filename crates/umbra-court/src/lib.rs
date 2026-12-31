//! UMBRA Court: computing on encrypted bits so that a wrong step can be proved.
//!
//! - [`scheme`], [`gate`], [`circuit`]: gate bootstrapping in exact arithmetic,
//!   and an auction made of it.
//! - [`trace`]: what a worker commits to while it computes.
//! - [`check`]: the one step that a contract runs.
//! - [`court`], [`players`]: the moves of a dispute, and both sides of one.
//! - [`data`]: moves as Plutus data.
//!
//! The contract is in `contracts/cardano`. `docs/COURT.md` has the design, the
//! measurements and the limits. A research prototype: do not protect anything
//! with it.

pub mod check;
pub mod circuit;
pub mod court;
pub mod data;
pub mod field;
pub mod gate;
pub mod merkle;
pub mod params;
pub mod players;
pub mod scheme;
pub mod trace;
