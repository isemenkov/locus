//! `wp_presentation`, on `CLOCK_MONOTONIC`; feedback is collected and
//! presented by `present.rs`.

use smithay::delegate_presentation;

use crate::state::LocusState;

delegate_presentation!(LocusState);
