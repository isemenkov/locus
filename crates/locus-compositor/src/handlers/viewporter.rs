//! `wp_viewporter`: Smithay keeps each surface's source and destination;
//! the render path crops and scales by them.

use smithay::delegate_viewporter;

use crate::state::LocusState;

delegate_viewporter!(LocusState);
