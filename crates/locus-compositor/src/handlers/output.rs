use smithay::delegate_output;
use smithay::wayland::output::OutputHandler;

use crate::state::LocusState;

impl OutputHandler for LocusState {}

delegate_output!(LocusState);
